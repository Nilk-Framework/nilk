//! [`WalletConnect`]: the [`Connector`] over a [`WalletConnectBackend`].

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nilk_web3::address::solana;
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    AccountId, ChainId, ConnectRequest, Connector, EventHub, Namespace, Peer, Session, SignRequest,
    SignResponse, TransactionPayload, WalletEvent, WalletEvents, Web3Config, Web3Error,
};
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};

use crate::backend::{
    BackendEvent, ConnectArgs, InitArgs, Metadata, NamespaceRequest, RequestArgs, SessionInfo,
    TopicArgs, WalletConnectBackend,
};
use crate::client::{Opener, RustBackend, launcher};
use crate::encoding::{base64, from_base64, from_hex, hex};
use crate::registry::WalletInfo;

/// How long a connect waits for the user to answer in the wallet.
const PROPOSAL_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// How long after the user comes back to the app a connect or request
/// still waits for the wallet's answer, which can trail the switch back.
const RESUME_GRACE: Duration = Duration::from_secs(4);

/// The RPC methods asked for in `namespace` when the
/// [`ConnectRequest`] names none.
pub fn default_methods(namespace: &str) -> &'static [&'static str] {
    match namespace {
        Namespace::EIP155 => &[
            "personal_sign",
            "eth_signTypedData_v4",
            "eth_sendTransaction",
            "eth_signTransaction",
            "wallet_switchEthereumChain",
        ],
        Namespace::SOLANA => &[
            "solana_signMessage",
            "solana_signTransaction",
            "solana_signAndSendTransaction",
        ],
        Namespace::STELLAR => &["stellar_signXDR", "stellar_signAndSubmitXDR"],
        _ => &[],
    }
}

fn default_events(namespace: &str) -> &'static [&'static str] {
    match namespace {
        Namespace::EIP155 => &["accountsChanged", "chainChanged"],
        _ => &[],
    }
}

/// A [`Connector`] with id `"walletconnect"`, for wallet apps that speak
/// WalletConnect. Needs a [`Web3Config`] installed before the first
/// connect, for the app's name and redirect scheme.
#[derive(Clone)]
pub struct WalletConnect {
    inner: Arc<Inner>,
}

/// The same connector: clones are equal (so it can be a component prop).
impl PartialEq for WalletConnect {
    fn eq(&self, other: &WalletConnect) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

struct Inner {
    project_id: String,
    backend: Arc<dyn WalletConnectBackend>,
    hub: EventHub,
    uri: watch::Sender<Option<String>>,
    state: Mutex<State>,
    /// Serializes `init` and the event subscription.
    setup: tokio::sync::Mutex<bool>,
    /// The wallet app a connect opens, if one was picked.
    wallet_app: Mutex<Option<WalletInfo>>,
    /// Opens the wallet app.
    opener: Mutex<Opener>,
    /// Counts the times the app came back to the foreground.
    resumed: watch::Sender<u64>,
}

#[derive(Default)]
struct State {
    /// Connects waiting for their proposal, by pairing topic.
    waiting: HashMap<String, oneshot::Sender<Result<SessionInfo, Web3Error>>>,
    /// Proposal answers that came before their connect started waiting.
    early: HashMap<String, Result<SessionInfo, Web3Error>>,
    /// The live session's topic.
    topic: Option<String>,
}

impl WalletConnect {
    /// The connector over [`RustBackend`], with the project id from the
    /// WalletConnect (Reown) dashboard.
    pub fn new(project_id: impl Into<String>) -> WalletConnect {
        WalletConnect::with_backend(project_id, RustBackend::new())
    }

    /// The connector over another backend (a fake, in tests).
    pub fn with_backend(
        project_id: impl Into<String>,
        backend: impl WalletConnectBackend,
    ) -> WalletConnect {
        WalletConnect {
            inner: Arc::new(Inner {
                project_id: project_id.into(),
                backend: Arc::new(backend),
                hub: EventHub::new(),
                uri: watch::channel(None).0,
                state: Mutex::new(State::default()),
                setup: tokio::sync::Mutex::new(false),
                wallet_app: Mutex::new(None),
                opener: Mutex::new(launcher()),
                resumed: watch::channel(0).0,
            }),
        }
    }

    /// Picks the wallet app the next connects open with the pairing URI
    /// (from [`crate::registry`]). `None` opens nothing: the app shows
    /// [`WalletConnect::pairing_uri`] as a QR code instead.
    pub fn set_wallet_app(&self, wallet: Option<WalletInfo>) {
        *self
            .inner
            .wallet_app
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = wallet;
    }

    /// The wallet app picked with [`WalletConnect::set_wallet_app`].
    pub fn wallet_app(&self) -> Option<WalletInfo> {
        self.inner
            .wallet_app
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Replaces how the wallet app is opened (a recorder, in tests).
    pub fn set_opener(&self, opener: Opener) {
        *self.inner.opener.lock().unwrap_or_else(|e| e.into_inner()) = opener;
    }

    /// Opens the picked wallet app with `uri`, if one was picked.
    async fn open_wallet(&self, uri: &str) {
        let Some(link) = self.wallet_app().and_then(|w| w.connect_link(uri)) else {
            return;
        };
        let opener = self
            .inner
            .opener
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        opener(link).await;
    }

    /// Waits for `future`, unless the user comes back to the app and no
    /// answer arrives within [`RESUME_GRACE`]: then [`Web3Error::Cancelled`].
    async fn unless_abandoned<T>(
        &self,
        future: impl Future<Output = Result<T, Web3Error>>,
    ) -> Result<T, Web3Error> {
        let mut resumed = self.inner.resumed.subscribe();
        let abandoned = async move {
            if resumed.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
            tokio::time::sleep(RESUME_GRACE).await;
        };
        tokio::select! {
            result = future => result,
            () = abandoned => Err(Web3Error::Cancelled),
        }
    }

    /// The `wc:` URI of the connect in progress, to show as a QR code
    /// when no wallet app is on the phone. `None` between connects.
    pub fn pairing_uri(&self) -> watch::Receiver<Option<String>> {
        self.inner.uri.subscribe()
    }

    /// The sessions the SDK kept from earlier runs.
    pub fn sessions(&self) -> BoxFuture<'_, Result<Vec<Session>, Web3Error>> {
        Box::pin(async move {
            self.setup().await?;
            let sessions = self.inner.backend.sessions().await?;
            sessions.into_iter().map(|s| self.session(s)).collect()
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Calls `init` and starts following events, once.
    async fn setup(&self) -> Result<(), Web3Error> {
        let mut done = self.inner.setup.lock().await;
        if *done {
            return Ok(());
        }
        let config = Web3Config::get().ok_or_else(|| {
            Web3Error::InvalidRequest(
                "install a Web3Config (with the app's name and redirect scheme) before connecting"
                    .into(),
            )
        })?;
        let events = self.inner.backend.events();
        self.inner
            .backend
            .init(InitArgs {
                project_id: self.inner.project_id.clone(),
                metadata: Metadata {
                    name: config.name.clone(),
                    description: config.description.clone(),
                    url: config.url.clone().unwrap_or_default(),
                    icons: config.icon.iter().cloned().collect(),
                    redirect: config.redirect_url(),
                },
            })
            .await?;
        self.follow(events);
        *done = true;
        Ok(())
    }

    fn follow(&self, mut events: crate::backend::BackendEvents) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let this = Arc::downgrade(&self.inner);
        runtime.spawn(async move {
            while let Some(event) = events.next().await {
                let Some(inner) = this.upgrade() else { return };
                WalletConnect { inner }.handle(event);
            }
        });
    }

    fn handle(&self, event: BackendEvent) {
        match event {
            BackendEvent::Proposal {
                pairing_topic,
                session,
                error,
            } => {
                let result = match (session, error) {
                    (Some(session), _) => Ok(session),
                    (None, Some(error)) => Err(error.into()),
                    (None, None) => Err(Web3Error::Other("empty proposal answer".into())),
                };
                let mut state = self.state();
                match state.waiting.remove(&pairing_topic) {
                    Some(tx) => {
                        let _ = tx.send(result);
                    }
                    None => {
                        state.early.insert(pairing_topic, result);
                    }
                }
            }
            BackendEvent::Update { session } => {
                if !self.is_live(&session.topic) {
                    return;
                }
                match self.session(session) {
                    Ok(session) => self.inner.hub.send(WalletEvent::Session(session)),
                    Err(e) => nilk::log::warn!("nilk-walletconnect: bad session update: {e}"),
                }
            }
            BackendEvent::Delete { topic } => self.ended(&topic, "the wallet ended the session"),
            BackendEvent::Expire { topic } => self.ended(&topic, "the session expired"),
            BackendEvent::Event {
                topic,
                chain,
                name,
                data,
            } => {
                if !self.is_live(&topic) {
                    return;
                }
                let data: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
                if let Some(event) = wallet_event(&chain, &name, &data) {
                    self.inner.hub.send(event);
                }
            }
        }
    }

    fn is_live(&self, topic: &str) -> bool {
        self.state().topic.as_deref() == Some(topic)
    }

    fn ended(&self, topic: &str, reason: &str) {
        {
            let mut state = self.state();
            if state.topic.as_deref() != Some(topic) {
                return;
            }
            state.topic = None;
        }
        self.inner.hub.send(WalletEvent::Disconnected {
            reason: Some(reason.to_owned()),
        });
    }

    /// A [`Session`] from the SDK's report.
    fn session(&self, info: SessionInfo) -> Result<Session, Web3Error> {
        let invalid = |e: nilk_web3::ParseIdError| Web3Error::Other(format!("bad session: {e}"));
        let accounts: Vec<AccountId> = info
            .accounts
            .iter()
            .map(|a| a.parse().map_err(invalid))
            .collect::<Result<_, _>>()?;
        let mut chains: Vec<ChainId> = info
            .chains
            .iter()
            .map(|c| c.parse().map_err(invalid))
            .collect::<Result<_, _>>()?;
        for account in &accounts {
            if !chains.contains(account.chain()) {
                chains.push(account.chain().clone());
            }
        }
        Ok(Session {
            id: info.topic,
            connector: self.id().to_owned(),
            accounts,
            chains,
            expiry: info.expiry,
            peer: info.peer.map(|p| Peer {
                name: p.name,
                url: p.url,
                icon: p.icons.into_iter().next(),
            }),
        })
    }

    async fn wait_for_proposal(&self, pairing_topic: String) -> Result<SessionInfo, Web3Error> {
        let rx = {
            let mut state = self.state();
            if let Some(early) = state.early.remove(&pairing_topic) {
                return early;
            }
            let (tx, rx) = oneshot::channel();
            state.waiting.insert(pairing_topic.clone(), tx);
            rx
        };
        let answer = async {
            match tokio::time::timeout(PROPOSAL_TIMEOUT, rx).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(_)) => Err(Web3Error::Other("the connect was dropped".into())),
                Err(_) => Err(Web3Error::Timeout),
            }
        };
        let result = self.unless_abandoned(answer).await;
        self.state().waiting.remove(&pairing_topic);
        result
    }
}

/// The `connect` arguments for `request`: chains grouped by namespace,
/// with the methods asked for (or each namespace's defaults).
fn connect_args(request: &ConnectRequest) -> ConnectArgs {
    let group = |chains: &[ChainId]| {
        let mut out: BTreeMap<String, NamespaceRequest> = BTreeMap::new();
        for chain in chains {
            let namespace = chain.namespace();
            let entry = out
                .entry(namespace.to_owned())
                .or_insert_with(|| NamespaceRequest {
                    chains: Vec::new(),
                    methods: if request.methods.is_empty() {
                        default_methods(namespace)
                            .iter()
                            .map(|m| m.to_string())
                            .collect()
                    } else {
                        request.methods.clone()
                    },
                    events: default_events(namespace)
                        .iter()
                        .map(|e| e.to_string())
                        .collect(),
                });
            entry.chains.push(chain.to_string());
        }
        out
    };
    ConnectArgs {
        required: group(&request.chains),
        optional: group(&request.optional_chains),
    }
}

/// A WalletConnect session event as a [`WalletEvent`].
fn wallet_event(chain: &str, name: &str, data: &Value) -> Option<WalletEvent> {
    let chain: ChainId = chain.parse().ok()?;
    match name {
        "accountsChanged" => {
            let accounts = data
                .as_array()?
                .iter()
                .filter_map(|a| chain.account(a.as_str()?).ok())
                .collect();
            Some(WalletEvent::AccountsChanged(accounts))
        }
        "chainChanged" => {
            // EIP-1193 gives the chain id as a hex or decimal number.
            let id = match data {
                Value::String(s) => match s.strip_prefix("0x") {
                    Some(hex) => u64::from_str_radix(hex, 16).ok()?,
                    None => s.parse().ok()?,
                },
                Value::Number(n) => n.as_u64()?,
                _ => return None,
            };
            Some(WalletEvent::ChainChanged(ChainId::evm(id)))
        }
        _ => None,
    }
}

/// The JSON-RPC method and params for `request`, and how to read the
/// answer.
fn rpc(request: &SignRequest) -> Result<(String, Value, Reply), Web3Error> {
    let unsupported = |what: &str| Web3Error::UnsupportedMethod(what.to_owned());
    let namespace = request.chain().namespace().to_owned();
    Ok(match (request, namespace.as_str()) {
        (SignRequest::Message { account, message }, Namespace::EIP155) => (
            "personal_sign".into(),
            json!([hex(message), account.address()]),
            Reply::HexSignature,
        ),
        (SignRequest::Message { account, message }, Namespace::SOLANA) => (
            "solana_signMessage".into(),
            json!({ "message": solana::encode_base58(message), "pubkey": account.address() }),
            Reply::Base58Signature,
        ),
        (SignRequest::TypedData { account, data }, Namespace::EIP155) => (
            "eth_signTypedData_v4".into(),
            json!([account.address(), data.to_string()]),
            Reply::HexSignature,
        ),
        (
            SignRequest::Transaction {
                account,
                transaction: TransactionPayload::Json(tx),
                send,
            },
            Namespace::EIP155,
        ) => {
            let mut tx = tx.clone();
            if let Some(object) = tx.as_object_mut() {
                object
                    .entry("from")
                    .or_insert_with(|| Value::String(account.address().to_owned()));
            }
            if *send {
                ("eth_sendTransaction".into(), json!([tx]), Reply::Hash)
            } else {
                ("eth_signTransaction".into(), json!([tx]), Reply::HexSigned)
            }
        }
        (
            SignRequest::Transaction {
                transaction: TransactionPayload::Bytes(tx),
                send,
                ..
            },
            Namespace::SOLANA,
        ) => {
            let params = json!({ "transaction": base64(tx) });
            if *send {
                (
                    "solana_signAndSendTransaction".into(),
                    params,
                    Reply::SolanaSent,
                )
            } else {
                ("solana_signTransaction".into(), params, Reply::SolanaSigned)
            }
        }
        (
            SignRequest::Transaction {
                transaction: TransactionPayload::Bytes(xdr),
                send,
                ..
            },
            Namespace::STELLAR,
        ) => {
            let params = json!({ "xdr": base64(xdr) });
            if *send {
                (
                    "stellar_signAndSubmitXDR".into(),
                    params,
                    Reply::StellarSent,
                )
            } else {
                ("stellar_signXDR".into(), params, Reply::StellarSigned)
            }
        }
        (SignRequest::Raw { method, params, .. }, _) => {
            (method.clone(), params.clone(), Reply::Raw)
        }
        (SignRequest::Message { .. }, _) => return Err(unsupported("message signing")),
        (SignRequest::TypedData { .. }, _) => return Err(unsupported("typed data")),
        (SignRequest::Transaction { .. }, _) => {
            return Err(Web3Error::InvalidRequest(format!(
                "this transaction format isn't taken on {namespace}"
            )));
        }
        _ => return Err(unsupported("this request")),
    })
}

/// How to read a wallet's answer.
enum Reply {
    HexSignature,
    Base58Signature,
    Hash,
    HexSigned,
    SolanaSent,
    SolanaSigned,
    StellarSent,
    StellarSigned,
    Raw,
}

impl Reply {
    fn read(self, result: Value) -> Result<SignResponse, Web3Error> {
        let bad = || Web3Error::Other("the wallet's answer has an unexpected shape".into());
        let field = |name: &str| result.get(name).and_then(Value::as_str).map(str::to_owned);
        Ok(match self {
            Reply::HexSignature => {
                SignResponse::Signature(from_hex(result.as_str().ok_or_else(bad)?).ok_or_else(bad)?)
            }
            Reply::Base58Signature => SignResponse::Signature(
                solana::decode_base58(&field("signature").ok_or_else(bad)?).map_err(|_| bad())?,
            ),
            Reply::Hash => {
                SignResponse::TransactionHash(result.as_str().ok_or_else(bad)?.to_owned())
            }
            Reply::HexSigned => SignResponse::SignedTransaction(
                from_hex(result.as_str().ok_or_else(bad)?).ok_or_else(bad)?,
            ),
            Reply::SolanaSent => SignResponse::TransactionHash(field("signature").ok_or_else(bad)?),
            Reply::SolanaSigned => SignResponse::SignedTransaction(
                from_base64(&field("transaction").ok_or_else(bad)?).ok_or_else(bad)?,
            ),
            Reply::StellarSent => SignResponse::TransactionHash(
                field("hash").or_else(|| field("status")).ok_or_else(bad)?,
            ),
            Reply::StellarSigned => SignResponse::SignedTransaction(
                from_base64(&field("signedXDR").ok_or_else(bad)?).ok_or_else(bad)?,
            ),
            Reply::Raw => SignResponse::Raw(result),
        })
    }
}

impl Connector for WalletConnect {
    fn id(&self) -> &str {
        "walletconnect"
    }

    fn name(&self) -> &str {
        "WalletConnect"
    }

    fn namespaces(&self) -> Vec<Namespace> {
        [Namespace::EIP155, Namespace::SOLANA, Namespace::STELLAR]
            .into_iter()
            .map(|n| Namespace::new(n).expect("valid namespace"))
            .collect()
    }

    fn connect(&self, request: ConnectRequest) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            self.setup().await?;
            let pairing = self.inner.backend.connect(connect_args(&request)).await?;
            self.inner.uri.send_replace(Some(pairing.uri.clone()));
            self.open_wallet(&pairing.uri).await;
            let answer = self.wait_for_proposal(pairing.pairing_topic).await;
            self.inner.uri.send_replace(None);
            let session = self.session(answer?)?;
            self.state().topic = Some(session.id.clone());
            Ok(session)
        })
    }

    fn disconnect(&self, session: Session) -> BoxFuture<'_, Result<(), Web3Error>> {
        Box::pin(async move {
            {
                let mut state = self.state();
                if state.topic.as_deref() == Some(session.id.as_str()) {
                    state.topic = None;
                }
            }
            self.inner
                .backend
                .disconnect(TopicArgs { topic: session.id })
                .await
        })
    }

    fn request(
        &self,
        session: Session,
        request: SignRequest,
    ) -> BoxFuture<'_, Result<SignResponse, Web3Error>> {
        Box::pin(async move {
            let (method, params, reply) = rpc(&request)?;
            let result = self
                .unless_abandoned(self.inner.backend.request(RequestArgs {
                    topic: session.id,
                    chain: request.chain().to_string(),
                    method,
                    params: params.to_string(),
                }))
                .await?;
            let value = serde_json::from_str(&result.result)
                .map_err(|_| Web3Error::Other("the wallet's answer is not JSON".into()))?;
            reply.read(value)
        })
    }

    fn switch_chain(
        &self,
        mut session: Session,
        chain: ChainId,
    ) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            if !session.chains.contains(&chain) {
                return Err(Web3Error::UnsupportedChain(chain));
            }
            if let Some(id) = chain.evm_chain_id() {
                let current = session.chain().cloned().unwrap_or_else(|| chain.clone());
                self.inner
                    .backend
                    .request(RequestArgs {
                        topic: session.id.clone(),
                        chain: current.to_string(),
                        method: "wallet_switchEthereumChain".into(),
                        params: json!([{ "chainId": format!("0x{id:x}") }]).to_string(),
                    })
                    .await?;
            }
            session.chains.retain(|c| *c != chain);
            session.chains.insert(0, chain);
            Ok(session)
        })
    }

    fn events(&self) -> WalletEvents {
        self.inner.hub.subscribe()
    }

    fn app_resumed(&self) {
        self.inner.resumed.send_modify(|n| *n += 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_chains_by_namespace() {
        let request = ConnectRequest::new([ChainId::ETHEREUM, ChainId::evm(137), ChainId::SOLANA])
            .optional([ChainId::STELLAR]);
        let args = connect_args(&request);
        assert_eq!(args.required["eip155"].chains, ["eip155:1", "eip155:137"]);
        assert!(
            args.required["eip155"]
                .methods
                .contains(&"personal_sign".to_owned())
        );
        assert_eq!(
            args.required["eip155"].events,
            ["accountsChanged", "chainChanged"]
        );
        assert_eq!(args.required["solana"].chains.len(), 1);
        assert_eq!(args.optional["stellar"].chains, ["stellar:pubnet"]);
    }

    #[test]
    fn asked_methods_replace_the_defaults() {
        let request = ConnectRequest::new([ChainId::ETHEREUM]).methods(["personal_sign"]);
        assert_eq!(
            connect_args(&request).required["eip155"].methods,
            ["personal_sign"]
        );
    }

    #[test]
    fn maps_a_personal_sign() {
        let account: AccountId = "eip155:1:0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"
            .parse()
            .unwrap();
        let (method, params, _) = rpc(&SignRequest::message(account, "hi")).unwrap();
        assert_eq!(method, "personal_sign");
        assert_eq!(
            params,
            json!(["0x6869", "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"])
        );
    }

    #[test]
    fn reads_chain_changes_in_hex_and_decimal() {
        assert_eq!(
            wallet_event("eip155:1", "chainChanged", &json!("0x89")),
            Some(WalletEvent::ChainChanged(ChainId::evm(137)))
        );
        assert_eq!(
            wallet_event("eip155:1", "chainChanged", &json!(10)),
            Some(WalletEvent::ChainChanged(ChainId::evm(10)))
        );
    }
}
