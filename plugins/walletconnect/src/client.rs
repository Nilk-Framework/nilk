//! [`RustBackend`]: WalletConnect v2's Sign protocol (the app's side), in
//! Rust, over the relay.
//!
//! - **Connecting:** a new pairing (a random key and its topic) goes to
//!   the wallet as a `wc:` URI. The app publishes `wc_sessionPropose` on
//!   the pairing topic with a fresh X25519 key; the wallet answers with
//!   its own key, both derive the session key, and the wallet settles the
//!   session (`wc_sessionSettle`) on the session topic.
//! - **Requests** are `wc_sessionRequest`s on the session topic; the
//!   answer comes back with the same id. After publishing one, the client
//!   opens the wallet app through its redirect link (#49).
//! - **The wallet's own messages** (update, extend, event, delete, ping)
//!   are answered and turned into [`BackendEvent`]s.
//! - **State** (relay identity, pairings, sessions and their keys) is
//!   saved after every change, in secure storage by default (#48).
//!
//! The relay connection and message handling run on one thread of their
//! own, with a small runtime.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nilk_web3::Web3Error;
use nilk_web3::wallet::BoxFuture;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use crate::backend::{
    BackendEvent, BackendEvents, ConnectArgs, ErrorInfo, InitArgs, NamespaceRequest, Pairing,
    PeerInfo, RequestArgs, RequestResult, SessionInfo, TopicArgs, WalletConnectBackend,
};
use crate::crypto::{ClientKey, Envelope, KeyPair, SymKey, open, seal};
use crate::protocol::{
    DeleteParams, EventParams, ExtendParams, InnerRequest, Message, Participant, PeerMetadata,
    ProposalNamespace, ProposeParams, ProposeResult, Redirect, Relay as RelayInfo, Request,
    Response, RpcError, SessionRequestParams, SettleParams, UpdateParams, pairing_uri, publish_for,
};
use crate::relay::{Incoming, Relay, RelayConfig, Transport, WebSocket, unix_now};
use crate::store::{Persisted, SecureStore, StateStore, StoredPairing, StoredSession};

/// How long a pairing stays open for the wallet to answer.
const PAIRING_TTL: u64 = 300;
/// How long a request waits for the wallet.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

/// Opens a URL in another app (the wallet). Tests record instead.
pub type Opener = Arc<dyn Fn(String) -> BoxFuture<'static, ()> + Send + Sync>;

/// The [`Opener`] that opens URLs through `nilk-url-launcher`.
pub fn launcher() -> Opener {
    Arc::new(|url: String| -> BoxFuture<'static, ()> {
        let call = nilk_url_launcher::launch(&url);
        Box::pin(async move {
            if let Err(e) = call.await {
                log::warn!("nilk-walletconnect: couldn't open the wallet: {e}");
            }
        })
    })
}

/// The pure-Rust WalletConnect backend.
#[derive(Clone)]
pub struct RustBackend {
    shared: Arc<Shared>,
}

struct Shared {
    relay_url: String,
    transport: Arc<dyn Transport>,
    store: Arc<dyn StateStore>,
    opener: Opener,
    app_id: Option<String>,
    state: Mutex<State>,
    /// Subscribers to backend events.
    sinks: Mutex<Vec<mpsc::UnboundedSender<BackendEvent>>>,
}

#[derive(Default)]
struct State {
    started: bool,
    relay: Option<Relay>,
    /// Sends the state to the saver.
    saves: Option<mpsc::UnboundedSender<Save>>,
    metadata: PeerMetadata,
    client: Option<Arc<ClientKey>>,
    /// The key of every topic the client listens on.
    keys: HashMap<String, SymKey>,
    pairings: HashMap<String, StoredPairing>,
    sessions: HashMap<String, StoredSession>,
    /// Proposals waiting for the wallet, by request id.
    proposals: HashMap<u64, Proposal>,
    /// Session topics waiting for `wc_sessionSettle`, with their pairing.
    settling: HashMap<String, String>,
    /// Requests waiting for the wallet, by id.
    requests: HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>,
}

struct Proposal {
    pairing_topic: String,
    keys: KeyPair,
}

enum Save {
    State(String),
    Clear,
}

impl Default for RustBackend {
    fn default() -> RustBackend {
        RustBackend::new()
    }
}

impl RustBackend {
    /// The backend over the production relay, with state in secure
    /// storage and wallets opened through `nilk-url-launcher`.
    pub fn new() -> RustBackend {
        RustBackend::with_parts(
            crate::relay::RELAY_URL,
            Arc::new(WebSocket),
            Arc::new(SecureStore),
            launcher(),
        )
    }

    /// The backend with its parts replaced: a test relay, a memory store,
    /// an opener that records.
    pub fn with_parts(
        relay_url: impl Into<String>,
        transport: Arc<dyn Transport>,
        store: Arc<dyn StateStore>,
        opener: Opener,
    ) -> RustBackend {
        RustBackend {
            shared: Arc::new(Shared {
                relay_url: relay_url.into(),
                transport,
                store,
                opener,
                app_id: None,
                state: Mutex::new(State::default()),
                sinks: Mutex::new(Vec::new()),
            }),
        }
    }

    /// Sends the app's package name (Android) or bundle id (iOS) to the
    /// relay, for projects restricted to listed apps. The iOS bundle id is
    /// `app.id` with each `_` as `-`.
    pub fn app_id(self, id: impl Into<String>) -> RustBackend {
        let shared = Arc::try_unwrap(self.shared).unwrap_or_else(|_| {
            panic!("RustBackend::app_id must be called before the backend is shared")
        });
        RustBackend {
            shared: Arc::new(Shared {
                app_id: Some(id.into()),
                ..shared
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn emit(&self, event: BackendEvent) {
        let mut sinks = self.shared.sinks.lock().unwrap_or_else(|e| e.into_inner());
        sinks.retain(|sink| sink.send(event.clone()).is_ok());
    }

    fn relay(&self) -> Result<Relay, Web3Error> {
        self.state()
            .relay
            .clone()
            .ok_or_else(|| Web3Error::Other("WalletConnect isn't initialised".into()))
    }

    /// Loads the state, starts the relay thread and subscribes to every
    /// stored topic.
    async fn start(&self, project_id: String, metadata: PeerMetadata) -> Result<(), Web3Error> {
        let stored = match self.shared.store.load().await {
            Ok(Some(text)) => serde_json::from_str::<Persisted>(&text).unwrap_or_default(),
            Ok(None) => Persisted::default(),
            Err(e) => {
                log::warn!("nilk-walletconnect: couldn't read the saved sessions: {e}");
                Persisted::default()
            }
        };
        let client = Arc::new(
            stored
                .client_seed
                .as_deref()
                .and_then(SymKey::from_hex)
                .map(|seed| ClientKey::from_seed(*seed.as_bytes()))
                .unwrap_or_else(ClientKey::generate),
        );
        let now = unix_now();
        let (incoming_tx, incoming_rx) = mpsc::unbounded_channel();
        let token_key = client.clone();
        let aud = self.shared.relay_url.clone();
        let config = RelayConfig {
            url: self.shared.relay_url.clone(),
            project_id,
            token: Arc::new(move |now| token_key.relay_token(&aud, now)),
            user_agent: format!(
                "wc-2/rust-nilk-{}/{}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS
            ),
            app_id: self.shared.app_id.clone(),
        };
        let (relay, relay_task) = Relay::new(config, self.shared.transport.clone(), incoming_tx);
        let (saves_tx, saves_rx) = mpsc::unbounded_channel();

        let mut topics = Vec::new();
        let mut expired = Vec::new();
        {
            let mut state = self.state();
            state.metadata = metadata;
            state.client = Some(client);
            state.relay = Some(relay.clone());
            state.saves = Some(saves_tx);
            for pairing in stored.pairings {
                if pairing.expiry <= now {
                    continue;
                }
                if let Some(key) = SymKey::from_hex(&pairing.sym_key) {
                    state.keys.insert(pairing.topic.clone(), key);
                    topics.push(pairing.topic.clone());
                    state.pairings.insert(pairing.topic.clone(), pairing);
                }
            }
            for session in stored.sessions {
                if session.expiry <= now {
                    expired.push(session.topic);
                    continue;
                }
                if let Some(key) = SymKey::from_hex(&session.sym_key) {
                    state.keys.insert(session.topic.clone(), key);
                    topics.push(session.topic.clone());
                    state.sessions.insert(session.topic.clone(), session);
                }
            }
        }

        let this = self.clone();
        let store = self.shared.store.clone();
        std::thread::Builder::new()
            .name("nilk-walletconnect".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime for WalletConnect");
                runtime.block_on(async move {
                    tokio::join!(
                        relay_task,
                        this.handle_incoming(incoming_rx),
                        save_loop(store, saves_rx),
                    );
                });
            })
            .map_err(|e| Web3Error::Other(format!("couldn't start WalletConnect: {e}")))?;

        for topic in topics {
            let _ = relay.subscribe(&topic).await;
        }
        for topic in expired {
            self.emit(BackendEvent::Expire { topic });
        }
        self.save();
        Ok(())
    }

    /// Saves the state (in the background, in order).
    fn save(&self) {
        let state = self.state();
        let Some(saves) = state.saves.clone() else {
            return;
        };
        if state.sessions.is_empty() && state.pairings.is_empty() && state.proposals.is_empty() {
            // Nothing to come back to: leave no trace (#48).
            let _ = saves.send(Save::Clear);
            return;
        }
        let persisted = Persisted {
            client_seed: state
                .client
                .as_ref()
                .map(|c| crate::encoding::hex(&c.seed()[..])),
            pairings: state.pairings.values().cloned().collect(),
            sessions: state.sessions.values().cloned().collect(),
        };
        drop(state);
        if let Ok(text) = serde_json::to_string(&persisted) {
            let _ = saves.send(Save::State(text));
        }
    }

    /// Seals and publishes a request on `topic`.
    async fn send_request(&self, topic: &str, request: &Request) -> Result<(), Web3Error> {
        let (key, relay) = {
            let state = self.state();
            let key = state
                .keys
                .get(topic)
                .cloned()
                .ok_or(Web3Error::NotConnected)?;
            (key, state.relay.clone().ok_or(Web3Error::NotConnected)?)
        };
        let text = serde_json::to_vec(request).expect("requests serialize");
        let (publish, _) = publish_for(&request.method);
        relay
            .publish(topic, seal(&key, &text), publish)
            .await
            .map_err(Web3Error::Network)
    }

    /// Seals and publishes a response on `topic`, without waiting.
    fn send_response(&self, topic: &str, method: &str, response: Response) {
        let (key, relay) = {
            let state = self.state();
            match (state.keys.get(topic).cloned(), state.relay.clone()) {
                (Some(key), Some(relay)) => (key, relay),
                _ => return,
            }
        };
        let text = serde_json::to_vec(&response).expect("responses serialize");
        let (_, publish) = publish_for(method);
        let send = relay.publish(topic, seal(&key, &text), publish);
        tokio::spawn(async move {
            if let Err(e) = send.await {
                log::warn!("nilk-walletconnect: couldn't answer the wallet: {e}");
            }
        });
    }

    async fn handle_incoming(&self, mut incoming: mpsc::UnboundedReceiver<Incoming>) {
        let mut expiry = tokio::time::interval(Duration::from_secs(60));
        loop {
            tokio::select! {
                message = incoming.recv() => {
                    let Some(message) = message else { return };
                    self.handle_message(message);
                }
                _ = expiry.tick() => self.expire_sessions(),
            }
        }
    }

    fn handle_message(&self, incoming: Incoming) {
        let Some(key) = self.state().keys.get(&incoming.topic).cloned() else {
            return;
        };
        let plain = match Envelope::parse(&incoming.message).and_then(|e| e.open(&key)) {
            Ok(plain) => plain,
            Err(e) => {
                log::warn!("nilk-walletconnect: dropped a message: {e}");
                return;
            }
        };
        let Ok(message) = serde_json::from_slice::<Message>(&plain) else {
            return;
        };
        match message {
            Message::Response(response) => self.handle_response(&incoming.topic, response),
            Message::Request(request) => self.handle_request(&incoming.topic, request),
        }
    }

    fn handle_response(&self, topic: &str, response: Response) {
        // A proposal's answer, on the pairing topic.
        let proposal = self.state().proposals.remove(&response.id);
        if let Some(proposal) = proposal {
            self.proposal_answered(proposal, response);
            return;
        }
        let waiting = self.state().requests.remove(&response.id);
        if let Some(tx) = waiting {
            let result = match (response.result, response.error) {
                (_, Some(error)) => Err(error),
                (Some(result), None) => Ok(result),
                (None, None) => Ok(Value::Null),
            };
            let _ = tx.send(result);
        }
        let _ = topic;
    }

    fn proposal_answered(&self, proposal: Proposal, response: Response) {
        let pairing_topic = proposal.pairing_topic.clone();
        if let Some(error) = response.error {
            self.save();
            self.emit(BackendEvent::Proposal {
                pairing_topic,
                session: None,
                error: Some(rpc_error_info(&error)),
            });
            return;
        }
        let answer = response
            .result
            .and_then(|r| serde_json::from_value::<ProposeResult>(r).ok());
        let Some(session_key) = answer
            .as_ref()
            .and_then(|a| proposal.keys.agree_hex(&a.responder_public_key))
        else {
            self.emit(BackendEvent::Proposal {
                pairing_topic,
                session: None,
                error: Some(ErrorInfo {
                    code: "other".into(),
                    message: "the wallet's answer had no usable key".into(),
                }),
            });
            return;
        };
        let session_topic = session_key.topic();
        let relay = {
            let mut state = self.state();
            state.keys.insert(session_topic.clone(), session_key);
            state.settling.insert(session_topic.clone(), pairing_topic);
            state.relay.clone()
        };
        if let Some(relay) = relay {
            let subscribe = relay.subscribe(&session_topic);
            tokio::spawn(async move {
                let _ = subscribe.await;
            });
        }
    }

    fn handle_request(&self, topic: &str, request: Request) {
        let ok = |this: &RustBackend| {
            this.send_response(
                topic,
                &request.method,
                Response::ok(request.id, Value::Bool(true)),
            )
        };
        match request.method.as_str() {
            "wc_sessionSettle" => {
                let pairing_topic = self.state().settling.remove(topic);
                let Some(pairing_topic) = pairing_topic else {
                    return;
                };
                let params = match serde_json::from_value::<SettleParams>(request.params.clone()) {
                    Ok(params) => params,
                    Err(_) => {
                        self.send_response(
                            topic,
                            &request.method,
                            Response::err(request.id, 8000, "Session settlement failed."),
                        );
                        return;
                    }
                };
                let session = {
                    let mut state = self.state();
                    let sym_key = state
                        .keys
                        .get(topic)
                        .map(SymKey::to_hex)
                        .unwrap_or_default();
                    let session = StoredSession {
                        topic: topic.to_owned(),
                        sym_key,
                        pairing_topic: pairing_topic.clone(),
                        namespaces: params.namespaces,
                        peer: params.controller.metadata,
                        expiry: params.expiry,
                    };
                    state.sessions.insert(topic.to_owned(), session.clone());
                    // The pairing lives on for 30 days, for later sessions.
                    if let Some(pairing) = state.pairings.get_mut(&pairing_topic) {
                        pairing.expiry = unix_now() + 30 * 86_400;
                    }
                    session
                };
                ok(self);
                self.save();
                self.emit(BackendEvent::Proposal {
                    pairing_topic,
                    session: Some(session_info(&session)),
                    error: None,
                });
            }
            "wc_sessionUpdate" => {
                let Ok(params) = serde_json::from_value::<UpdateParams>(request.params.clone())
                else {
                    return;
                };
                let session = {
                    let mut state = self.state();
                    let Some(session) = state.sessions.get_mut(topic) else {
                        return;
                    };
                    session.namespaces = params.namespaces;
                    session.clone()
                };
                ok(self);
                self.save();
                self.emit(BackendEvent::Update {
                    session: session_info(&session),
                });
            }
            "wc_sessionExtend" => {
                if let Ok(params) = serde_json::from_value::<ExtendParams>(request.params.clone()) {
                    if let Some(session) = self.state().sessions.get_mut(topic) {
                        session.expiry = params.expiry;
                    }
                    self.save();
                }
                ok(self);
            }
            "wc_sessionEvent" => {
                ok(self);
                if let Ok(params) = serde_json::from_value::<EventParams>(request.params.clone()) {
                    self.emit(BackendEvent::Event {
                        topic: topic.to_owned(),
                        chain: params.chain_id,
                        name: params.event.name,
                        data: params.event.data.to_string(),
                    });
                }
            }
            "wc_sessionDelete" => {
                ok(self);
                self.forget_session(topic);
                self.emit(BackendEvent::Delete {
                    topic: topic.to_owned(),
                });
            }
            "wc_pairingDelete" => {
                ok(self);
                let relay = {
                    let mut state = self.state();
                    state.pairings.remove(topic);
                    state.keys.remove(topic);
                    state.relay.clone()
                };
                if let Some(relay) = relay {
                    relay.unsubscribe(topic);
                }
                self.save();
            }
            "wc_sessionPing" | "wc_pairingPing" => ok(self),
            _ => self.send_response(
                topic,
                &request.method,
                Response::err(request.id, 10001, "Unsupported method."),
            ),
        }
    }

    /// Drops a session and its keys, and stops listening on its topic.
    fn forget_session(&self, topic: &str) {
        let relay = {
            let mut state = self.state();
            state.sessions.remove(topic);
            state.keys.remove(topic);
            state.relay.clone()
        };
        if let Some(relay) = relay {
            relay.unsubscribe(topic);
        }
        self.save();
    }

    fn expire_sessions(&self) {
        let now = unix_now();
        let expired: Vec<String> = {
            let mut state = self.state();
            state.pairings.retain(|_, p| p.expiry > now);
            state
                .sessions
                .values()
                .filter(|s| s.expiry <= now)
                .map(|s| s.topic.clone())
                .collect()
        };
        for topic in expired {
            self.forget_session(&topic);
            self.emit(BackendEvent::Expire { topic });
        }
    }
}

async fn save_loop(store: Arc<dyn StateStore>, mut saves: mpsc::UnboundedReceiver<Save>) {
    while let Some(save) = saves.recv().await {
        // Only the latest state matters.
        let mut latest = save;
        while let Ok(next) = saves.try_recv() {
            latest = next;
        }
        let result = match latest {
            Save::State(text) => store.save(text).await,
            Save::Clear => store.clear().await,
        };
        if let Err(e) = result {
            log::warn!("nilk-walletconnect: couldn't save the sessions: {e}");
        }
    }
}

/// The [`SessionInfo`] the connector reads.
fn session_info(session: &StoredSession) -> SessionInfo {
    let mut accounts = Vec::new();
    let mut chains = Vec::new();
    for namespace in session.namespaces.values() {
        accounts.extend(namespace.accounts.iter().cloned());
        for chain in namespace.chains.iter().flatten() {
            if !chains.contains(chain) {
                chains.push(chain.clone());
            }
        }
    }
    let redirect = session.peer.redirect.as_ref();
    SessionInfo {
        topic: session.topic.clone(),
        accounts,
        chains,
        expiry: Some(session.expiry),
        peer: Some(PeerInfo {
            name: session.peer.name.clone(),
            url: (!session.peer.url.is_empty()).then(|| session.peer.url.clone()),
            icons: session.peer.icons.clone(),
            redirect: redirect.and_then(|r| r.native.clone().or_else(|| r.universal.clone())),
        }),
    }
}

/// A wallet's JSON-RPC error as a [`Web3Error`] code.
fn rpc_error_info(error: &RpcError) -> ErrorInfo {
    let code = match error.code {
        // WalletConnect's and EIP-1193's "user rejected".
        5000 | 5001 | 5002 | 4001 => "user_rejected",
        5100 => "unsupported_chain",
        5101 | 4100 | 4200 | 10001 => "unsupported_method",
        4900 | 4901 | 6000 => "not_connected",
        _ => "rpc",
    };
    ErrorInfo {
        code: code.into(),
        message: error.message.clone(),
    }
}

fn web3_error(error: RpcError) -> Web3Error {
    match rpc_error_info(&error).code.as_str() {
        "user_rejected" => Web3Error::UserRejected,
        "unsupported_method" => Web3Error::UnsupportedMethod(error.message),
        "not_connected" => Web3Error::NotConnected,
        _ => Web3Error::Rpc {
            code: error.code,
            message: error.message,
        },
    }
}

fn namespaces(
    map: &std::collections::BTreeMap<String, NamespaceRequest>,
) -> std::collections::BTreeMap<String, ProposalNamespace> {
    map.iter()
        .map(|(name, ns)| {
            (
                name.clone(),
                ProposalNamespace {
                    chains: ns.chains.clone(),
                    methods: ns.methods.clone(),
                    events: ns.events.clone(),
                },
            )
        })
        .collect()
}

impl WalletConnectBackend for RustBackend {
    fn init(&self, args: InitArgs) -> BoxFuture<'_, Result<(), Web3Error>> {
        Box::pin(async move {
            {
                let mut state = self.state();
                if state.started {
                    return Ok(());
                }
                state.started = true;
            }
            let redirect = (!args.metadata.redirect.is_empty()).then(|| Redirect {
                native: Some(args.metadata.redirect.clone()),
                universal: None,
            });
            let metadata = PeerMetadata {
                name: args.metadata.name,
                description: args.metadata.description,
                url: args.metadata.url,
                icons: args.metadata.icons,
                redirect,
            };
            let started = self.start(args.project_id, metadata).await;
            if started.is_err() {
                self.state().started = false;
            }
            started
        })
    }

    fn connect(&self, args: ConnectArgs) -> BoxFuture<'_, Result<Pairing, Web3Error>> {
        Box::pin(async move {
            let relay = self.relay()?;
            let pairing_key = SymKey::generate();
            let pairing_topic = pairing_key.topic();
            let expiry = unix_now() + PAIRING_TTL;
            let keys = KeyPair::generate();
            let metadata = self.state().metadata.clone();
            let request = Request::new(
                "wc_sessionPropose",
                serde_json::to_value(ProposeParams {
                    relays: vec![RelayInfo::irn()],
                    required_namespaces: namespaces(&args.required),
                    optional_namespaces: namespaces(&args.optional),
                    proposer: Participant {
                        public_key: keys.public_hex(),
                        metadata,
                    },
                    expiry_timestamp: Some(expiry),
                })
                .expect("proposals serialize"),
            );
            {
                let mut state = self.state();
                state
                    .keys
                    .insert(pairing_topic.clone(), pairing_key.clone());
                state.pairings.insert(
                    pairing_topic.clone(),
                    StoredPairing {
                        topic: pairing_topic.clone(),
                        sym_key: pairing_key.to_hex(),
                        expiry,
                    },
                );
                state.proposals.insert(
                    request.id,
                    Proposal {
                        pairing_topic: pairing_topic.clone(),
                        keys,
                    },
                );
            }
            relay
                .subscribe(&pairing_topic)
                .await
                .map_err(Web3Error::Network)?;
            self.send_request(&pairing_topic, &request).await?;
            self.save();
            Ok(Pairing {
                uri: pairing_uri(&pairing_topic, &pairing_key.to_hex(), expiry),
                pairing_topic,
            })
        })
    }

    fn request(&self, args: RequestArgs) -> BoxFuture<'_, Result<RequestResult, Web3Error>> {
        Box::pin(async move {
            let params: Value = serde_json::from_str(&args.params)
                .map_err(|e| Web3Error::InvalidRequest(format!("params aren't JSON: {e}")))?;
            let redirect = {
                let state = self.state();
                let session = state
                    .sessions
                    .get(&args.topic)
                    .ok_or(Web3Error::NotConnected)?;
                session
                    .peer
                    .redirect
                    .as_ref()
                    .and_then(|r| r.native.clone().or_else(|| r.universal.clone()))
            };
            let request = Request::new(
                "wc_sessionRequest",
                serde_json::to_value(SessionRequestParams {
                    request: InnerRequest {
                        method: args.method,
                        params,
                        expiry_timestamp: Some(unix_now() + REQUEST_TIMEOUT.as_secs()),
                    },
                    chain_id: args.chain,
                })
                .expect("requests serialize"),
            );
            let (tx, rx) = oneshot::channel();
            self.state().requests.insert(request.id, tx);
            if let Err(e) = self.send_request(&args.topic, &request).await {
                self.state().requests.remove(&request.id);
                return Err(e);
            }
            // Take the user to the wallet to approve (#49).
            if let Some(url) = redirect {
                (self.shared.opener)(url).await;
            }
            let answer = tokio::time::timeout(REQUEST_TIMEOUT, rx).await;
            self.state().requests.remove(&request.id);
            match answer {
                Ok(Ok(Ok(result))) => Ok(RequestResult {
                    result: result.to_string(),
                }),
                Ok(Ok(Err(error))) => Err(web3_error(error)),
                Ok(Err(_)) => Err(Web3Error::Other("the request was dropped".into())),
                Err(_) => Err(Web3Error::Timeout),
            }
        })
    }

    fn disconnect(&self, args: TopicArgs) -> BoxFuture<'_, Result<(), Web3Error>> {
        Box::pin(async move {
            let pairing = self
                .state()
                .sessions
                .get(&args.topic)
                .map(|s| s.pairing_topic.clone());
            let Some(pairing_topic) = pairing else {
                // Already gone.
                return Ok(());
            };
            // Tell the wallet, as well as we can: the session ends here
            // either way.
            let delete = Request::new(
                "wc_sessionDelete",
                serde_json::to_value(DeleteParams::user_disconnected()).expect("serializes"),
            );
            let _ = self.send_request(&args.topic, &delete).await;
            let still_used = self
                .state()
                .sessions
                .values()
                .any(|s| s.topic != args.topic && s.pairing_topic == pairing_topic);
            if !still_used {
                let delete = Request::new(
                    "wc_pairingDelete",
                    serde_json::to_value(DeleteParams::user_disconnected()).expect("serializes"),
                );
                let _ = self.send_request(&pairing_topic, &delete).await;
                let relay = {
                    let mut state = self.state();
                    state.pairings.remove(&pairing_topic);
                    state.keys.remove(&pairing_topic);
                    state.relay.clone()
                };
                if let Some(relay) = relay {
                    relay.unsubscribe(&pairing_topic);
                }
            }
            self.forget_session(&args.topic);
            Ok(())
        })
    }

    fn sessions(&self) -> BoxFuture<'_, Result<Vec<SessionInfo>, Web3Error>> {
        Box::pin(async move {
            let now = unix_now();
            Ok(self
                .state()
                .sessions
                .values()
                .filter(|s| s.expiry > now)
                .map(session_info)
                .collect())
        })
    }

    fn events(&self) -> BackendEvents {
        let (tx, events) = BackendEvents::channel();
        self.shared
            .sinks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(tx);
        events
    }
}

/// The session topic both sides derive from a proposal and its answer.
/// For tests' fake wallets.
#[doc(hidden)]
pub fn session_topic(proposer_public: &str, responder: &KeyPair) -> Option<String> {
    responder.agree_hex(proposer_public).map(|key| key.topic())
}

/// Reads a `wc:` URI's topic and key. For tests' fake wallets.
#[doc(hidden)]
pub fn parse_pairing_uri(uri: &str) -> Option<(String, SymKey)> {
    let rest = uri.strip_prefix("wc:")?;
    let (topic, query) = rest.split_once('@')?;
    let query = query.split_once('?')?.1;
    let key = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("symKey="))?;
    Some((topic.to_owned(), SymKey::from_hex(key)?))
}

/// Opens a type 0 envelope. For tests' fake wallets.
#[doc(hidden)]
pub fn open_message(key: &SymKey, text: &str) -> Option<Value> {
    serde_json::from_slice(&open(key, text).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pairing_uris() {
        let key = SymKey::generate();
        let uri = pairing_uri(&key.topic(), &key.to_hex(), 1);
        let (topic, parsed) = parse_pairing_uri(&uri).unwrap();
        assert_eq!(topic, key.topic());
        assert_eq!(parsed, key);
    }

    #[test]
    fn maps_wallet_errors() {
        let e = |code| {
            web3_error(RpcError {
                code,
                message: "m".into(),
            })
        };
        assert_eq!(e(5000), Web3Error::UserRejected);
        assert_eq!(e(4001), Web3Error::UserRejected);
        assert_eq!(e(4200), Web3Error::UnsupportedMethod("m".into()));
        assert_eq!(
            e(-32000),
            Web3Error::Rpc {
                code: -32000,
                message: "m".into()
            }
        );
    }
}
