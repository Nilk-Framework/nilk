//! Wallets, connectors and sessions (#36).
//!
//! A [`Connector`] is one way to reach a wallet: WalletConnect, an
//! embedded wallet, a mock for tests. A [`Wallet`] holds the connectors an
//! app offers and at most one live [`Session`] with one of them, and is
//! what the hooks in [`crate::hooks`] read.
//!
//! Signing goes through [`Wallet::sign`], which takes a [`UserAction`]: a
//! request to sign can only start while the user's press or tap is being
//! handled, never from a timer, an effect or a background task.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use nilk::UserAction;
use nilk::plugin::PluginError;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::caip::{AccountId, ChainId, Namespace};

/// A boxed future that can run on the background pool.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// ---------------------------------------------------------------------------
// Connector

/// One way to reach a wallet. Implement it for a new kind of wallet; apps
/// only see it through [`Wallet`].
///
/// Every method takes owned arguments and returns a boxed `Send` future,
/// so the trait is object safe and calls can run on the background pool.
pub trait Connector: Send + Sync + 'static {
    /// A stable id, such as `"walletconnect"` or `"mock"`.
    fn id(&self) -> &str;

    /// A name to show people, such as "WalletConnect".
    fn name(&self) -> &str;

    /// The chain families this connector can serve.
    fn namespaces(&self) -> Vec<Namespace>;

    /// Asks the wallet for a session. Usually leaves the app (to a wallet
    /// app or a QR code) and resolves once the user approves or refuses.
    fn connect(&self, request: ConnectRequest) -> BoxFuture<'_, Result<Session, Web3Error>>;

    /// Ends `session`. Ending one the wallet already ended is not an error.
    fn disconnect(&self, session: Session) -> BoxFuture<'_, Result<(), Web3Error>>;

    /// Sends `request` to the wallet in `session` and waits for its
    /// answer. [`Wallet::sign`] has already checked the user action and
    /// that the account is in the session.
    fn request(
        &self,
        session: Session,
        request: SignRequest,
    ) -> BoxFuture<'_, Result<SignResponse, Web3Error>>;

    /// Asks the wallet to move `session` to `chain`, and returns the
    /// session as it is afterwards. Connectors that can't switch fail with
    /// [`Web3Error::UnsupportedMethod`].
    fn switch_chain(
        &self,
        session: Session,
        chain: ChainId,
    ) -> BoxFuture<'_, Result<Session, Web3Error>>;

    /// Changes the wallet makes on its own: accounts, chain, the session
    /// ending. Each call returns a new subscriber.
    fn events(&self) -> WalletEvents;

    /// The app came back to the foreground. Connectors that sent the user
    /// to a wallet app use it to stop waiting when the user returns
    /// without answering ([`Web3Error::Cancelled`]). Does nothing by
    /// default.
    fn app_resumed(&self) {}
}

/// What a connector is, for a list of ways to connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorInfo {
    pub id: String,
    pub name: String,
    pub namespaces: Vec<Namespace>,
}

/// What to ask a wallet for when connecting.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ConnectRequest {
    /// Chains the session must cover; the wallet refuses if it can't.
    pub chains: Vec<ChainId>,
    /// Chains it may cover too.
    #[serde(default)]
    pub optional_chains: Vec<ChainId>,
    /// RPC methods the app will call, such as `personal_sign`. Empty means
    /// the connector's defaults for each namespace.
    #[serde(default)]
    pub methods: Vec<String>,
}

impl ConnectRequest {
    /// A request for `chains`, with the connector's default methods.
    pub fn new(chains: impl IntoIterator<Item = ChainId>) -> ConnectRequest {
        ConnectRequest {
            chains: chains.into_iter().collect(),
            ..ConnectRequest::default()
        }
    }

    /// Adds chains the session may cover.
    pub fn optional(mut self, chains: impl IntoIterator<Item = ChainId>) -> ConnectRequest {
        self.optional_chains.extend(chains);
        self
    }

    /// Adds RPC methods the app will call.
    pub fn methods<S: Into<String>>(
        mut self,
        methods: impl IntoIterator<Item = S>,
    ) -> ConnectRequest {
        self.methods.extend(methods.into_iter().map(Into::into));
        self
    }
}

// ---------------------------------------------------------------------------
// Session

/// A live connection to a wallet: who it is, and which accounts and chains
/// the user shared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// The connector's id for this session (a WalletConnect topic, say).
    pub id: String,
    /// The [`Connector::id`] that made it.
    pub connector: String,
    /// The accounts the user shared, first the one to use by default.
    pub accounts: Vec<AccountId>,
    /// The chains the session covers, first the current one.
    pub chains: Vec<ChainId>,
    /// When the session ends on its own, in seconds since the Unix epoch.
    #[serde(default)]
    pub expiry: Option<u64>,
    /// The wallet on the other end, when it says.
    #[serde(default)]
    pub peer: Option<Peer>,
}

impl Session {
    /// The current chain: the first of [`chains`](Self::chains).
    pub fn chain(&self) -> Option<&ChainId> {
        self.chains.first()
    }

    /// The default account: the first one on the current chain, else the
    /// first one.
    pub fn account(&self) -> Option<&AccountId> {
        let chain = self.chain();
        self.accounts
            .iter()
            .find(|a| Some(a.chain()) == chain)
            .or_else(|| self.accounts.first())
    }

    /// The accounts on `chain`.
    pub fn accounts_on<'a>(&'a self, chain: &'a ChainId) -> impl Iterator<Item = &'a AccountId> {
        self.accounts.iter().filter(move |a| a.chain() == chain)
    }

    /// Whether the session has ended on its own by `now` (seconds since
    /// the Unix epoch).
    pub fn is_expired_at(&self, now: u64) -> bool {
        self.expiry.is_some_and(|expiry| now >= expiry)
    }

    /// Whether the session has ended on its own.
    pub fn is_expired(&self) -> bool {
        self.is_expired_at(unix_now())
    }
}

/// The wallet at the other end of a session.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Peer {
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

// ---------------------------------------------------------------------------
// Requests

/// Something to ask the wallet to sign (and maybe send).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SignRequest {
    /// A message the user reads before signing: `personal_sign` on EVM,
    /// `signMessage` on Solana, SEP-53 on Stellar.
    Message {
        account: AccountId,
        message: Vec<u8>,
    },
    /// Structured data: EIP-712 on EVM.
    TypedData {
        account: AccountId,
        data: serde_json::Value,
    },
    /// A transaction. With `send` the wallet signs and submits it and
    /// answers with its hash; without, it answers with the signed bytes.
    Transaction {
        account: AccountId,
        transaction: TransactionPayload,
        send: bool,
    },
    /// Any other RPC method on `chain`, passed through as is.
    Raw {
        chain: ChainId,
        method: String,
        params: serde_json::Value,
    },
}

impl SignRequest {
    /// A message to sign, from text.
    pub fn message(account: AccountId, message: impl Into<String>) -> SignRequest {
        SignRequest::Message {
            account,
            message: message.into().into_bytes(),
        }
    }

    /// The account that must sign, if the request names one.
    pub fn account(&self) -> Option<&AccountId> {
        match self {
            SignRequest::Message { account, .. }
            | SignRequest::TypedData { account, .. }
            | SignRequest::Transaction { account, .. } => Some(account),
            SignRequest::Raw { .. } => None,
        }
    }

    /// The chain the request is for.
    pub fn chain(&self) -> &ChainId {
        match self {
            SignRequest::Raw { chain, .. } => chain,
            _ => self.account().expect("has an account").chain(),
        }
    }
}

/// A transaction as the chain's wallets take it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "format", content = "value", rename_all = "snake_case")]
pub enum TransactionPayload {
    /// A JSON object, as EVM wallets take for `eth_sendTransaction`.
    Json(serde_json::Value),
    /// Serialized bytes, as Solana and Stellar wallets take.
    Bytes(Vec<u8>),
}

/// The wallet's answer to a [`SignRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SignResponse {
    /// A signature over a message or typed data.
    Signature(Vec<u8>),
    /// The hash (or signature, on Solana) of a sent transaction.
    TransactionHash(String),
    /// A signed transaction, not sent.
    SignedTransaction(Vec<u8>),
    /// The answer to a [`SignRequest::Raw`].
    Raw(serde_json::Value),
}

// ---------------------------------------------------------------------------
// Errors

/// Why a wallet call failed. Each kind has a stable [`code`](Self::code),
/// the same one native connectors use over their channel.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Web3Error {
    /// The user said no in the wallet.
    UserRejected,
    /// The wallet app isn't installed; the string names it.
    WalletNotInstalled(String),
    /// The wallet or connector doesn't support this chain.
    UnsupportedChain(ChainId),
    /// The wallet or connector doesn't support this method.
    UnsupportedMethod(String),
    /// There is no session (or none with that account).
    NotConnected,
    /// The wallet didn't answer in time.
    Timeout,
    /// The user came back from the wallet app without answering.
    Cancelled,
    /// The relay or an RPC node couldn't be reached.
    Network(String),
    /// The session ended on its own.
    SessionExpired,
    /// The request was malformed.
    InvalidRequest(String),
    /// A sign request was made outside a press or tap (see
    /// [`UserAction`]).
    NoUserAction,
    /// A node answered a JSON-RPC call with an error object.
    Rpc { code: i64, message: String },
    /// A native error with a code not listed here.
    Native(PluginError),
    /// Anything else.
    Other(String),
}

impl Web3Error {
    pub const USER_REJECTED: &str = "user_rejected";
    pub const WALLET_NOT_INSTALLED: &str = "wallet_not_installed";
    pub const UNSUPPORTED_CHAIN: &str = "unsupported_chain";
    pub const UNSUPPORTED_METHOD: &str = "unsupported_method";
    pub const NOT_CONNECTED: &str = "not_connected";
    pub const TIMEOUT: &str = "timeout";
    pub const CANCELLED: &str = "cancelled";
    pub const NETWORK: &str = "network";
    pub const SESSION_EXPIRED: &str = "session_expired";
    pub const INVALID_REQUEST: &str = "invalid_request";
    pub const NO_USER_ACTION: &str = "no_user_action";
    pub const RPC: &str = "rpc";
    pub const OTHER: &str = "other";

    /// The stable code for this kind of error. A [`Native`](Self::Native)
    /// error keeps its own code.
    pub fn code(&self) -> &str {
        match self {
            Web3Error::UserRejected => Self::USER_REJECTED,
            Web3Error::WalletNotInstalled(_) => Self::WALLET_NOT_INSTALLED,
            Web3Error::UnsupportedChain(_) => Self::UNSUPPORTED_CHAIN,
            Web3Error::UnsupportedMethod(_) => Self::UNSUPPORTED_METHOD,
            Web3Error::NotConnected => Self::NOT_CONNECTED,
            Web3Error::Timeout => Self::TIMEOUT,
            Web3Error::Cancelled => Self::CANCELLED,
            Web3Error::Network(_) => Self::NETWORK,
            Web3Error::SessionExpired => Self::SESSION_EXPIRED,
            Web3Error::InvalidRequest(_) => Self::INVALID_REQUEST,
            Web3Error::NoUserAction => Self::NO_USER_ACTION,
            Web3Error::Rpc { .. } => Self::RPC,
            Web3Error::Native(e) => &e.code,
            Web3Error::Other(_) => Self::OTHER,
        }
    }

    /// Whether the user cancelled, which apps usually don't show as an
    /// error.
    pub fn is_user_rejected(&self) -> bool {
        matches!(self, Web3Error::UserRejected)
    }
}

impl fmt::Display for Web3Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Web3Error::UserRejected => f.write_str("the request was rejected in the wallet"),
            Web3Error::WalletNotInstalled(w) => write!(f, "{w} is not installed"),
            Web3Error::UnsupportedChain(c) => write!(f, "chain {c} is not supported"),
            Web3Error::UnsupportedMethod(m) => write!(f, "method {m} is not supported"),
            Web3Error::NotConnected => f.write_str("no wallet is connected"),
            Web3Error::Timeout => f.write_str("the wallet did not answer in time"),
            Web3Error::Cancelled => f.write_str("you came back without answering in the wallet"),
            Web3Error::Network(m) => write!(f, "network error: {m}"),
            Web3Error::SessionExpired => f.write_str("the wallet session expired"),
            Web3Error::InvalidRequest(m) => write!(f, "invalid request: {m}"),
            Web3Error::NoUserAction => {
                f.write_str("a wallet request must start from a press or tap")
            }
            Web3Error::Rpc { code, message } => write!(f, "the node answered {code}: {message}"),
            Web3Error::Native(e) => write!(f, "{e}"),
            Web3Error::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Web3Error {}

/// Native connectors report errors with the codes above; the message
/// fills in the detail for the kinds that carry one.
impl From<PluginError> for Web3Error {
    fn from(e: PluginError) -> Web3Error {
        match e.code.as_str() {
            Web3Error::USER_REJECTED => Web3Error::UserRejected,
            Web3Error::WALLET_NOT_INSTALLED => Web3Error::WalletNotInstalled(e.message),
            Web3Error::UNSUPPORTED_CHAIN => match e.message.parse() {
                Ok(chain) => Web3Error::UnsupportedChain(chain),
                Err(_) => Web3Error::Native(e),
            },
            Web3Error::UNSUPPORTED_METHOD => Web3Error::UnsupportedMethod(e.message),
            Web3Error::NOT_CONNECTED => Web3Error::NotConnected,
            Web3Error::TIMEOUT => Web3Error::Timeout,
            Web3Error::CANCELLED => Web3Error::Cancelled,
            Web3Error::NETWORK => Web3Error::Network(e.message),
            Web3Error::SESSION_EXPIRED => Web3Error::SessionExpired,
            Web3Error::INVALID_REQUEST => Web3Error::InvalidRequest(e.message),
            _ => Web3Error::Native(e),
        }
    }
}

// ---------------------------------------------------------------------------
// Events

/// A change in the wallet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[non_exhaustive]
pub enum WalletEvent {
    /// [`Wallet::status`] changed.
    Status(Status),
    /// A session started, or its accounts or chains changed.
    Session(Session),
    /// The user picked other accounts in the wallet.
    AccountsChanged(Vec<AccountId>),
    /// The wallet moved to another chain.
    ChainChanged(ChainId),
    /// The session ended, from either side; `reason` says why when known.
    Disconnected { reason: Option<String> },
}

/// Sends [`WalletEvent`]s to any number of subscribers: streams
/// ([`subscribe`](Self::subscribe)) and callbacks ([`watch`](Self::watch)).
/// Connectors keep one and return [`subscribe`](Self::subscribe) from
/// [`Connector::events`]. Clones send to the same subscribers.
#[derive(Clone)]
pub struct EventHub {
    tx: broadcast::Sender<WalletEvent>,
    watchers: Arc<Mutex<Vec<(WatchId, Watcher)>>>,
}

type Watcher = Arc<dyn Fn(&WalletEvent) + Send + Sync>;

/// A callback added with [`EventHub::watch`] or [`Wallet::watch`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WatchId(u64);

impl fmt::Debug for EventHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventHub")
            .field("subscribers", &self.tx.receiver_count())
            .field("watchers", &lock(&self.watchers).len())
            .finish()
    }
}

impl Default for EventHub {
    fn default() -> EventHub {
        EventHub::new()
    }
}

impl EventHub {
    pub fn new() -> EventHub {
        EventHub {
            tx: broadcast::channel(64).0,
            watchers: Arc::default(),
        }
    }

    /// Sends `event` to every current subscriber. Without subscribers it
    /// is dropped. Callbacks run here, on the sending thread.
    pub fn send(&self, event: WalletEvent) {
        let watchers: Vec<Watcher> = lock(&self.watchers)
            .iter()
            .map(|(_, w)| w.clone())
            .collect();
        for watcher in watchers {
            watcher(&event);
        }
        let _ = self.tx.send(event);
    }

    /// Calls `f` with each event from now on, on the thread that sends it,
    /// until [`unwatch`](Self::unwatch).
    pub fn watch(&self, f: impl Fn(&WalletEvent) + Send + Sync + 'static) -> WatchId {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = WatchId(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        lock(&self.watchers).push((id, Arc::new(f)));
        id
    }

    /// Stops a callback added with [`watch`](Self::watch).
    pub fn unwatch(&self, id: WatchId) {
        lock(&self.watchers).retain(|(w, _)| *w != id);
    }

    /// A new subscriber, which sees events sent from now on.
    pub fn subscribe(&self) -> WalletEvents {
        WalletEvents {
            rx: self.tx.subscribe(),
        }
    }
}

/// A subscription to [`WalletEvent`]s.
#[derive(Debug)]
pub struct WalletEvents {
    rx: broadcast::Receiver<WalletEvent>,
}

impl WalletEvents {
    /// The next event, or `None` once the sender is gone. A subscriber
    /// that falls far behind skips the events it missed.
    pub async fn next(&mut self) -> Option<WalletEvent> {
        loop {
            match self.rx.recv().await {
                Ok(event) => return Some(event),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Wallet

/// Where a [`Wallet`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Disconnected,
    /// A connect is waiting for the user to approve it in the wallet.
    Connecting,
    Connected,
}

/// The connectors an app offers, and the session with one of them.
///
/// `Wallet` is a cheap handle: clones share the same state. Apps usually
/// use [`Wallet::global`] or give one to a subtree with
/// [`provide_wallet`](crate::hooks::provide_wallet), and read it with
/// [`use_wallet`](crate::hooks::use_wallet).
#[derive(Clone)]
pub struct Wallet {
    inner: Arc<Inner>,
}

struct Inner {
    connectors: Mutex<Vec<Arc<dyn Connector>>>,
    state: Mutex<State>,
    hub: EventHub,
}

#[derive(Default)]
struct State {
    status: Status,
    session: Option<Session>,
    connector: Option<Arc<dyn Connector>>,
    /// Bumped on each connect and disconnect, so a forwarder for an old
    /// session stops touching the state.
    generation: u64,
    forward: Option<tokio::task::JoinHandle<()>>,
}

impl fmt::Debug for Wallet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.state();
        f.debug_struct("Wallet")
            .field("status", &state.status)
            .field("session", &state.session.as_ref().map(|s| &s.id))
            .finish_non_exhaustive()
    }
}

impl PartialEq for Wallet {
    /// Two handles are equal when they share the same state.
    fn eq(&self, other: &Wallet) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Default for Wallet {
    fn default() -> Wallet {
        Wallet::new()
    }
}

impl Wallet {
    /// A wallet with no connectors.
    pub fn new() -> Wallet {
        Wallet {
            inner: Arc::new(Inner {
                connectors: Mutex::new(Vec::new()),
                state: Mutex::new(State::default()),
                hub: EventHub::new(),
            }),
        }
    }

    /// The app's default wallet, which hooks use when no
    /// [`provide_wallet`](crate::hooks::provide_wallet) is above them.
    pub fn global() -> Wallet {
        static GLOBAL: OnceLock<Wallet> = OnceLock::new();
        GLOBAL.get_or_init(Wallet::new).clone()
    }

    /// Adds `connector`, replacing one with the same id.
    pub fn add_connector(&self, connector: impl Connector) -> &Wallet {
        let connector: Arc<dyn Connector> = Arc::new(connector);
        let mut connectors = lock(&self.inner.connectors);
        connectors.retain(|c| c.id() != connector.id());
        connectors.push(connector);
        self
    }

    /// The connectors, in the order they were added.
    pub fn connectors(&self) -> Vec<ConnectorInfo> {
        lock(&self.inner.connectors)
            .iter()
            .map(|c| ConnectorInfo {
                id: c.id().to_owned(),
                name: c.name().to_owned(),
                namespaces: c.namespaces(),
            })
            .collect()
    }

    /// Tells every connector the app came back to the foreground (see
    /// [`Connector::app_resumed`]). `use_wallet` calls it.
    pub fn app_resumed(&self) {
        let connectors: Vec<Arc<dyn Connector>> = self
            .inner
            .connectors
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for connector in connectors {
            connector.app_resumed();
        }
    }

    pub fn status(&self) -> Status {
        self.state().status
    }

    /// The live session, if any. An expired one counts as none.
    pub fn session(&self) -> Option<Session> {
        self.state().session.clone().filter(|s| !s.is_expired())
    }

    /// The session's accounts, or none.
    pub fn accounts(&self) -> Vec<AccountId> {
        self.session().map(|s| s.accounts).unwrap_or_default()
    }

    /// The session's default account.
    pub fn account(&self) -> Option<AccountId> {
        self.session().and_then(|s| s.account().cloned())
    }

    /// The session's current chain.
    pub fn chain(&self) -> Option<ChainId> {
        self.session().and_then(|s| s.chain().cloned())
    }

    /// Changes from now on: status, session, accounts, chain.
    pub fn events(&self) -> WalletEvents {
        self.inner.hub.subscribe()
    }

    /// Calls `f` with each change from now on, on the thread that makes
    /// it, until [`unwatch`](Self::unwatch). Keep `f` short: hand the
    /// event to the UI thread (as [`use_wallet`](crate::hooks::use_wallet)
    /// does with a [`UiSender`](nilk::UiSender)).
    pub fn watch(&self, f: impl Fn(&WalletEvent) + Send + Sync + 'static) -> WatchId {
        self.inner.hub.watch(f)
    }

    /// Stops a callback added with [`watch`](Self::watch).
    pub fn unwatch(&self, id: WatchId) {
        self.inner.hub.unwatch(id);
    }

    /// Connects with the connector whose id is `connector`, ending any
    /// session first. Resolves when the user approves or refuses.
    pub fn connect(
        &self,
        connector: &str,
        request: ConnectRequest,
    ) -> impl Future<Output = Result<Session, Web3Error>> + Send + 'static {
        let wallet = self.clone();
        let found = lock(&self.inner.connectors)
            .iter()
            .find(|c| c.id() == connector)
            .cloned();
        let id = connector.to_owned();
        async move {
            let connector =
                found.ok_or_else(|| Web3Error::Other(format!("no connector with id {id}")))?;
            if request.chains.is_empty() {
                return Err(Web3Error::InvalidRequest("no chains to connect to".into()));
            }
            wallet.disconnect().await.ok();
            let generation = wallet.set_status(Status::Connecting);
            match connector.connect(request).await {
                Ok(session) => {
                    wallet.connected(generation, connector, session.clone());
                    Ok(session)
                }
                Err(e) => {
                    wallet.with_state(|s| {
                        if s.generation == generation {
                            s.status = Status::Disconnected;
                        }
                    });
                    wallet
                        .inner
                        .hub
                        .send(WalletEvent::Status(Status::Disconnected));
                    Err(e)
                }
            }
        }
    }

    /// Ends the session, if there is one: here at once (the status, the
    /// session and the events), and with the wallet when the returned
    /// future runs. Ending it here first means a screen that disconnects
    /// and closes at once (cancelling the task it ran the future in)
    /// still leaves the app disconnected.
    pub fn disconnect(&self) -> impl Future<Output = Result<(), Web3Error>> + Send + 'static {
        let ended = self.with_state(|s| {
            s.generation += 1;
            if let Some(forward) = s.forward.take() {
                forward.abort();
            }
            s.status = Status::Disconnected;
            s.session.take().zip(s.connector.take())
        });
        if ended.is_some() {
            self.inner
                .hub
                .send(WalletEvent::Disconnected { reason: None });
            self.inner
                .hub
                .send(WalletEvent::Status(Status::Disconnected));
        }
        async move {
            match ended {
                Some((session, connector)) => connector.disconnect(session).await,
                None => Ok(()),
            }
        }
    }

    /// Asks the wallet to move to `chain`.
    pub fn switch_chain(
        &self,
        chain: ChainId,
    ) -> impl Future<Output = Result<Session, Web3Error>> + Send + 'static {
        let wallet = self.clone();
        let live = self.live();
        async move {
            let (session, connector, generation) = live?;
            let session = connector.switch_chain(session, chain.clone()).await?;
            wallet.with_state(|s| {
                if s.generation == generation {
                    s.session = Some(session.clone());
                }
            });
            wallet.inner.hub.send(WalletEvent::Session(session.clone()));
            wallet.inner.hub.send(WalletEvent::ChainChanged(chain));
            Ok(session)
        }
    }

    /// Asks the wallet to sign (and maybe send) `request`.
    ///
    /// `action` must be the press or tap being handled now: the checks
    /// run here, before the future is made, so a request can't start
    /// from a timer, an effect or a task. The request's account must be
    /// in the session.
    pub fn sign(
        &self,
        action: UserAction,
        request: SignRequest,
    ) -> impl Future<Output = Result<SignResponse, Web3Error>> + Send + 'static {
        let checked = self.check_sign(&action, &request);
        async move {
            let (session, connector) = checked?;
            connector.request(session, request).await
        }
    }

    /// Like [`sign`](Self::sign), for a request that needs data from the
    /// chain first (a nonce, fees, a recent blockhash): `action` is
    /// checked now, then `prepare` runs, then the request goes to the
    /// wallet, checked as `sign` checks it. The chain crates send
    /// transactions this way.
    pub fn sign_after(
        &self,
        action: UserAction,
        prepare: impl Future<Output = Result<SignRequest, Web3Error>> + Send + 'static,
    ) -> impl Future<Output = Result<SignResponse, Web3Error>> + Send + 'static {
        let now = if action.is_current() {
            Ok(self.clone())
        } else {
            Err(Web3Error::NoUserAction)
        };
        async move {
            let wallet = now?;
            let request = prepare.await?;
            let (session, connector) = wallet.check_session(&request)?;
            connector.request(session, request).await
        }
    }

    fn check_sign(
        &self,
        action: &UserAction,
        request: &SignRequest,
    ) -> Result<(Session, Arc<dyn Connector>), Web3Error> {
        if !action.is_current() {
            return Err(Web3Error::NoUserAction);
        }
        self.check_session(request)
    }

    /// The live session and its connector, if `request` fits the session.
    fn check_session(
        &self,
        request: &SignRequest,
    ) -> Result<(Session, Arc<dyn Connector>), Web3Error> {
        let (session, connector, _) = self.live()?;
        if let Some(account) = request.account()
            && !session.accounts.contains(account)
        {
            return Err(Web3Error::NotConnected);
        }
        if !session.chains.contains(request.chain()) {
            return Err(Web3Error::UnsupportedChain(request.chain().clone()));
        }
        check_typed_data_chain(request)?;
        Ok((session, connector))
    }

    /// The live session and its connector.
    fn live(&self) -> Result<(Session, Arc<dyn Connector>, u64), Web3Error> {
        let state = self.state();
        match (&state.session, &state.connector) {
            (Some(session), _) if session.is_expired() => Err(Web3Error::SessionExpired),
            (Some(session), Some(connector)) => {
                Ok((session.clone(), connector.clone(), state.generation))
            }
            _ => Err(Web3Error::NotConnected),
        }
    }

    fn set_status(&self, status: Status) -> u64 {
        let generation = self.with_state(|s| {
            s.status = status;
            s.generation
        });
        self.inner.hub.send(WalletEvent::Status(status));
        generation
    }

    /// Records a new session and forwards the connector's events for it.
    fn connected(&self, generation: u64, connector: Arc<dyn Connector>, session: Session) {
        let events = connector.events();
        let stale = self.with_state(|s| {
            if s.generation != generation {
                return true;
            }
            s.status = Status::Connected;
            s.session = Some(session.clone());
            s.connector = Some(connector);
            false
        });
        if stale {
            return;
        }
        let forward = self.forward(generation, events, session.expiry);
        self.with_state(|s| {
            if s.generation == generation {
                s.forward = forward;
            } else if let Some(forward) = forward {
                forward.abort();
            }
        });
        self.inner.hub.send(WalletEvent::Session(session));
        self.inner.hub.send(WalletEvent::Status(Status::Connected));
    }

    /// Applies the connector's events to the state and passes them on.
    /// Needs a tokio runtime (it runs in the connect task, on the
    /// background pool); without one, events from the wallet are not
    /// followed.
    ///
    /// It also ends the session when it expires (at `expiry`, in seconds
    /// since the Unix epoch), with a `Disconnected` event.
    fn forward(
        &self,
        generation: u64,
        mut events: WalletEvents,
        expiry: Option<u64>,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let handle = tokio::runtime::Handle::try_current().ok()?;
        let wallet = Arc::downgrade(&self.inner);
        Some(handle.spawn(async move {
            let mut expiry = expiry;
            loop {
                let next = match expiry {
                    Some(at) => {
                        let left = std::time::Duration::from_secs(at.saturating_sub(unix_now()));
                        match tokio::time::timeout(left, events.next()).await {
                            Ok(next) => next,
                            Err(_) => Some(WalletEvent::Disconnected {
                                reason: Some("the session expired".into()),
                            }),
                        }
                    }
                    None => events.next().await,
                };
                let Some(event) = next else { return };
                let Some(inner) = wallet.upgrade() else {
                    return;
                };
                let wallet = Wallet { inner };
                if !wallet.apply(generation, &event) {
                    return;
                }
                if let WalletEvent::Session(session) = &event {
                    expiry = session.expiry;
                }
                wallet.inner.hub.send(event.clone());
                if matches!(event, WalletEvent::Disconnected { .. }) {
                    wallet
                        .inner
                        .hub
                        .send(WalletEvent::Status(Status::Disconnected));
                    return;
                }
            }
        }))
    }

    /// Applies a connector event; false if the session it was for is gone.
    fn apply(&self, generation: u64, event: &WalletEvent) -> bool {
        self.with_state(|s| {
            if s.generation != generation {
                return false;
            }
            match event {
                WalletEvent::Session(session) => s.session = Some(session.clone()),
                WalletEvent::AccountsChanged(accounts) => {
                    if let Some(session) = &mut s.session {
                        session.accounts = accounts.clone();
                    }
                }
                WalletEvent::ChainChanged(chain) => {
                    if let Some(session) = &mut s.session {
                        session.chains.retain(|c| c != chain);
                        session.chains.insert(0, chain.clone());
                    }
                }
                WalletEvent::Disconnected { .. } => {
                    s.generation += 1;
                    s.status = Status::Disconnected;
                    s.session = None;
                    s.connector = None;
                    s.forward = None;
                }
                WalletEvent::Status(_) => {}
            }
            true
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        lock(&self.inner.state)
    }

    fn with_state<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state())
    }
}

/// EIP-712 data whose domain names a chain must be for the account's
/// chain: a signature for another chain could be replayed there.
fn check_typed_data_chain(request: &SignRequest) -> Result<(), Web3Error> {
    let SignRequest::TypedData { account, data } = request else {
        return Ok(());
    };
    let Some(expected) = account.chain().evm_chain_id() else {
        return Ok(());
    };
    let named = match data.pointer("/domain/chainId") {
        None | Some(serde_json::Value::Null) => return Ok(()),
        Some(serde_json::Value::Number(n)) => n.as_u64(),
        Some(serde_json::Value::String(s)) => match s.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => s.parse().ok(),
        },
        Some(_) => None,
    };
    match named {
        Some(id) if id == expected => Ok(()),
        Some(id) => Err(Web3Error::InvalidRequest(format!(
            "the typed data is for chain {id}, but the account is on chain {expected}"
        ))),
        None => Err(Web3Error::InvalidRequest(
            "the typed data's domain.chainId is not a number".into(),
        )),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
