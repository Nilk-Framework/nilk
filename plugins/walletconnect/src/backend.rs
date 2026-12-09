//! The [`WalletConnectBackend`] trait, the messages of the
//! `nilk.walletconnect` channel, and [`ChannelBackend`], which sends them.

use std::collections::BTreeMap;

use nilk::plugin::Channel;
use nilk_web3::Web3Error;
use nilk_web3::wallet::BoxFuture;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

/// What runs the WalletConnect protocol: Reown's SDKs over the channel
/// ([`ChannelBackend`]), or a fake in tests.
///
/// Its methods mirror the channel's (see the crate docs). The connector
/// calls `init` once before the others.
pub trait WalletConnectBackend: Send + Sync + 'static {
    fn init(&self, args: InitArgs) -> BoxFuture<'_, Result<(), Web3Error>>;
    fn connect(&self, args: ConnectArgs) -> BoxFuture<'_, Result<Pairing, Web3Error>>;
    fn request(&self, args: RequestArgs) -> BoxFuture<'_, Result<RequestResult, Web3Error>>;
    fn disconnect(&self, args: TopicArgs) -> BoxFuture<'_, Result<(), Web3Error>>;
    fn sessions(&self) -> BoxFuture<'_, Result<Vec<SessionInfo>, Web3Error>>;

    /// The `session` events from now on. Called once, in a task, before
    /// the first `connect`.
    fn events(&self) -> BackendEvents;
}

/// A stream of [`BackendEvent`]s.
pub struct BackendEvents {
    rx: mpsc::UnboundedReceiver<BackendEvent>,
}

impl BackendEvents {
    /// A stream and the sender that feeds it.
    pub fn channel() -> (mpsc::UnboundedSender<BackendEvent>, BackendEvents) {
        let (tx, rx) = mpsc::unbounded_channel();
        (tx, BackendEvents { rx })
    }

    /// The next event, or `None` once the sender is gone.
    pub async fn next(&mut self) -> Option<BackendEvent> {
        self.rx.recv().await
    }
}

// ---------------------------------------------------------------------------
// Messages

/// `init`: who the app is, for wallets to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitArgs {
    /// The project id from the Reown dashboard.
    pub project_id: String,
    pub metadata: Metadata,
}

/// The app, as wallets show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub name: String,
    pub description: String,
    pub url: String,
    pub icons: Vec<String>,
    /// The URL wallets open to come back: `scheme://`.
    pub redirect: String,
}

/// `connect`: what to ask for, by namespace (`eip155`, `solana`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectArgs {
    pub required: BTreeMap<String, NamespaceRequest>,
    pub optional: BTreeMap<String, NamespaceRequest>,
}

/// The chains, methods and events asked for in one namespace.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NamespaceRequest {
    /// CAIP-2 ids.
    pub chains: Vec<String>,
    pub methods: Vec<String>,
    pub events: Vec<String>,
}

/// The answer to `connect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    /// The `wc:` URI, to open in a wallet app or show as a QR code.
    pub uri: String,
    /// The topic the `proposal` event will carry.
    pub pairing_topic: String,
}

/// `request`: a JSON-RPC call in a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestArgs {
    pub topic: String,
    /// CAIP-2 id.
    pub chain: String,
    pub method: String,
    /// JSON text.
    pub params: String,
}

/// The wallet's answer to a `request`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestResult {
    /// JSON text.
    pub result: String,
}

/// `disconnect`: the session's topic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicArgs {
    pub topic: String,
}

/// A session as the SDK reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub topic: String,
    /// CAIP-10 ids.
    pub accounts: Vec<String>,
    /// CAIP-2 ids. May be empty: the chains are then those of `accounts`.
    #[serde(default)]
    pub chains: Vec<String>,
    /// Seconds since the Unix epoch.
    #[serde(default)]
    pub expiry: Option<u64>,
    #[serde(default)]
    pub peer: Option<PeerInfo>,
}

/// The wallet on the other end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerInfo {
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub icons: Vec<String>,
}

/// An error in an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorInfo {
    pub code: String,
    pub message: String,
}

impl From<ErrorInfo> for Web3Error {
    fn from(e: ErrorInfo) -> Web3Error {
        Web3Error::from(nilk::plugin::PluginError::new(e.code, e.message))
    }
}

/// The value of a `session` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BackendEvent {
    Proposal {
        pairing_topic: String,
        #[serde(default)]
        session: Option<SessionInfo>,
        #[serde(default)]
        error: Option<ErrorInfo>,
    },
    Update {
        session: SessionInfo,
    },
    Delete {
        topic: String,
    },
    Expire {
        topic: String,
    },
    Event {
        topic: String,
        chain: String,
        name: String,
        /// JSON text.
        data: String,
    },
}

// ---------------------------------------------------------------------------
// The native backend

const CHANNEL: Channel = Channel::new("nilk.walletconnect");

/// The backend over the `nilk.walletconnect` channel: Reown's Kotlin SDK
/// on Android (#46) and Swift SDK on iOS (#47).
#[derive(Debug, Clone, Copy, Default)]
pub struct ChannelBackend;

impl WalletConnectBackend for ChannelBackend {
    fn init(&self, args: InitArgs) -> BoxFuture<'_, Result<(), Web3Error>> {
        let call = CHANNEL.call::<_, ()>("init", &args);
        Box::pin(async move { Ok(call.await?) })
    }

    fn connect(&self, args: ConnectArgs) -> BoxFuture<'_, Result<Pairing, Web3Error>> {
        let call = CHANNEL.call("connect", &args);
        Box::pin(async move { Ok(call.await?) })
    }

    fn request(&self, args: RequestArgs) -> BoxFuture<'_, Result<RequestResult, Web3Error>> {
        let call = CHANNEL.call("request", &args);
        Box::pin(async move { Ok(call.await?) })
    }

    fn disconnect(&self, args: TopicArgs) -> BoxFuture<'_, Result<(), Web3Error>> {
        let call = CHANNEL.call::<_, ()>("disconnect", &args);
        Box::pin(async move { Ok(call.await?) })
    }

    fn sessions(&self) -> BoxFuture<'_, Result<Vec<SessionInfo>, Web3Error>> {
        let call = CHANNEL.call("sessions", &());
        Box::pin(async move { Ok(call.await?) })
    }

    fn events(&self) -> BackendEvents {
        let (tx, events) = BackendEvents::channel();
        let mut stream = CHANNEL.events::<BackendEvent>("session");
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                while let Some(event) = stream.next().await {
                    match event {
                        Ok(event) => {
                            if tx.send(event).is_err() {
                                return;
                            }
                        }
                        Err(e) => nilk::log::warn!("nilk-walletconnect: bad session event: {e}"),
                    }
                }
            });
        }
        events
    }
}
