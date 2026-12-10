//! Solana Mobile Wallet Adapter for Nilk apps (#58): a
//! [`nilk_web3::Connector`] that reaches Solana wallet apps on Android
//! (Phantom, Solflare, the MWA fake wallet, ...).
//!
//! ```ignore
//! use nilk_web3::{ChainId, ConnectRequest, Wallet, Web3Config};
//! use nilk_solana_mwa::SolanaMwa;
//!
//! Web3Config::new("Example", "example").url("https://example.com").install()?;
//! Wallet::global().add_connector(SolanaMwa::new());
//!
//! // In a component:
//! let wallet = use_wallet();
//! Button(label: "Connect", on_pressed: move |_| {
//!     wallet.connect("solana-mwa", ConnectRequest::new([ChainId::SOLANA]));
//! })
//! ```
//!
//! # How it works
//!
//! The Kotlin plugin uses the MWA client library: each call starts the
//! wallet app with an association intent, opens a local session with it,
//! and runs `authorize`, then (for signatures) the sign call, off the main
//! thread. Every sign call authorizes again with the token first, as MWA
//! sessions don't outlive one call.
//!
//! The wallet's auth token comes back to Rust, which keeps it in
//! `nilk-secure-storage` ([`store`]) so a later connect to the same
//! cluster skips the prompt. It never shows in logs or `Debug` output.
//! Disconnecting forgets it; [`SolanaMwa::deauthorize`] also revokes it
//! in the wallet.
//!
//! Wallets send public keys as raw bytes (base64 on the wire, decoded by
//! the client library); accounts are their base58 form. Clusters map to
//! MWA 2 chains in [`chain`].
//!
//! # iOS
//!
//! MWA is Android-only: on iOS the plugin answers every call with
//! `unsupported`. With the `walletconnect` feature, [`SolanaWallet`] (id
//! `"solana"`) picks MWA on Android and WalletConnect's `solana`
//! namespace elsewhere (#59).
//!
//! [`MwaBackend`] separates the connector from the native side, so tests
//! use a fake backend.

mod backend;
pub mod chain;
mod connector;
mod error;
mod native;
#[cfg(feature = "walletconnect")]
mod solana_wallet;
pub mod store;

pub use backend::{
    AuthToken, Authorization, AuthorizeArgs, DeauthorizeArgs, Identity, MwaAccount, MwaBackend,
    SignArgs, Signed,
};
pub use connector::{
    CONNECTOR_ID, SignOp, SignPlan, SolanaMwa, connect_chain, identity_from, plan, read,
};
pub use error::{NO_WALLET, code, map_error};
pub use native::{CHANNEL, NativeBackend};
#[cfg(feature = "walletconnect")]
pub use solana_wallet::{SOLANA_CONNECTOR_ID, SolanaRoute, SolanaWallet};
pub use store::{MemoryTokenStore, SecureTokenStore, StoredAuth, TokenStore};

pub use nilk_web3::Web3Error;
