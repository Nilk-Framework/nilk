//! WalletConnect for Nilk apps: a [`nilk_web3::Connector`] that reaches
//! wallet apps through WalletConnect v2.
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
//! # How it works
//!
//! The protocol runs in Rust, in [`RustBackend`]: no Reown SDK, so no SDK
//! license for apps to accept. It talks to the WalletConnect relay
//! (`wss://relay.walletconnect.org`) with a project id from the
//! WalletConnect (Reown) dashboard; the relay service has its own terms.
//!
//! - [`crypto`]: X25519 key agreement, ChaCha20-Poly1305 envelopes,
//!   topics, and the relay's Ed25519-signed token.
//! - [`protocol`]: the Sign protocol's JSON-RPC messages.
//! - [`relay`]: the WebSocket to the relay, on a thread of its own.
//! - [`RustBackend`]: pairing, sessions, requests and the wallet's own
//!   messages. Sessions are kept in `nilk-secure-storage` and wiped on
//!   disconnect (#48).
//! - [`registry`]: the wallet apps it knows, and which are installed
//!   (#50). [`WalletConnect::set_wallet_app`] picks one to open (#49).
//!
//! [`WalletConnectBackend`] separates the connector from the protocol, so
//! tests can use a fake backend, or a fake relay with the real one.

mod backend;
pub mod client;
mod connector;
pub mod crypto;
mod encoding;
pub mod protocol;
pub mod registry;
pub mod relay;
pub mod store;

pub use backend::{
    BackendEvent, BackendEvents, ConnectArgs, ErrorInfo, InitArgs, Metadata, NamespaceRequest,
    Pairing, PeerInfo, RequestArgs, RequestResult, SessionInfo, TopicArgs, WalletConnectBackend,
};
pub use client::{Opener, RustBackend, launcher};
pub use connector::{WalletConnect, default_methods};
pub use registry::{WalletInfo, installed_wallets, wallet, wallet_options, wallets};
pub use store::{MemoryStore, SecureStore, StateStore};

pub use nilk_web3::Web3Error;
