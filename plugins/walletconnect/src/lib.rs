//! WalletConnect for Nilk apps: a [`nilk_web3::Connector`] that reaches
//! wallet apps through WalletConnect (#45).
//!
//! ```ignore
//! use nilk_web3::{ChainId, ConnectRequest, Wallet, Web3Config};
//! use nilk_walletconnect::WalletConnect;
//!
//! Web3Config::new("Example", "example").install()?;
//! Wallet::global().add_connector(WalletConnect::new(env!("WALLETCONNECT_PROJECT_ID")));
//!
//! // In a component:
//! let wallet = use_wallet();
//! Button(label: "Connect", on_pressed: move |_| {
//!     wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]));
//! })
//! ```
//!
//! The protocol itself runs in Reown's Kotlin and Swift SDKs, behind the
//! [`WalletConnectBackend`] trait, so a pure-Rust client can replace them
//! later without apps changing. [`ChannelBackend`] is the native one;
//! tests use their own.
//!
//! # The `nilk.walletconnect` channel
//!
//! Values are CBOR as on every Nilk channel. JSON-RPC parameters and
//! results travel as JSON **text**, so they reach the wallet byte for
//! byte. Errors use the codes of [`Web3Error`]: native code maps Reown's
//! "user rejected" (5000 and EIP-1193's 4001) to `user_rejected`, an
//! unsupported chain to `unsupported_chain` (message: the CAIP-2 id), and
//! so on; others pass through as their own code.
//!
//! ## Methods
//!
//! | method | arguments | result |
//! |---|---|---|
//! | `init` | [`InitArgs`] | nothing. Called once, before anything else. |
//! | `connect` | [`ConnectArgs`] | [`Pairing`]: the `wc:` URI for a wallet app or a QR code. The session itself arrives as a `proposal` event. |
//! | `request` | [`RequestArgs`] | [`RequestResult`]: the wallet's JSON-RPC result. |
//! | `disconnect` | `{ topic }` | nothing. A topic already gone is not an error. |
//! | `sessions` | nothing | a list of [`SessionInfo`]: the sessions the SDK kept. |
//!
//! ## Events
//!
//! One event, `session`, whose value is a [`BackendEvent`] tagged by
//! `kind`:
//!
//! - `proposal`: the wallet answered a `connect`, with `pairing_topic`
//!   and either `session` (approved) or `error` (`{ code, message }`).
//! - `update`: a session's accounts or chains changed (`session`).
//! - `delete`: the wallet ended a session (`topic`).
//! - `expire`: a session expired (`topic`).
//! - `event`: a wallet event in a session: `topic`, `chain`, `name`
//!   (`accountsChanged`, `chainChanged`) and `data` (JSON text).

mod backend;
mod connector;
mod encoding;

pub use backend::{
    BackendEvent, BackendEvents, ChannelBackend, ConnectArgs, ErrorInfo, InitArgs, Metadata,
    NamespaceRequest, Pairing, PeerInfo, RequestArgs, RequestResult, SessionInfo, TopicArgs,
    WalletConnectBackend,
};
pub use connector::{WalletConnect, default_methods};

pub use nilk_web3::Web3Error;
