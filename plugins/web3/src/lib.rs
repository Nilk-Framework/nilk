//! Web3 for Nilk apps: chain and account ids, wallets, connectors,
//! sessions and hooks.
//!
//! - [`caip`]: chain ids (CAIP-2) and account ids (CAIP-10).
//! - [`address`]: checks and display for EVM, Solana and Stellar
//!   addresses.
//! - [`Secret`]: key material that can't be printed, logged or
//!   serialized, and is wiped from memory when dropped.
//! - [`wallet`]: the [`Connector`] trait, [`Session`], sign requests and
//!   the [`Wallet`] that holds them.
//! - [`hooks`]: [`use_wallet`], [`use_chain`], [`use_balance`],
//!   [`use_sign_message`] and [`use_send_transaction`].
//! - [`widgets`]: [`ConnectButton`], [`AccountChip`] and
//!   [`NetworkSwitcher`], themable with [`Web3Theme`].
//! - [`Web3Config`]: app-wide settings.
//! - `mock` (feature `mock`): [`MockWallet`](mock::MockWallet), for tests.
//!
//! Connectors come from other crates: `nilk-walletconnect` for wallet
//! apps.
//!
//! ## Signing needs the user
//!
//! A request to sign can only start while a press, tap or submitted text
//! is being handled: [`Wallet::sign`] takes a [`UserAction`](nilk::UserAction)
//! and the hooks check for one. Code in a timer, an effect or a task can't
//! ask the wallet to sign.

pub mod address;
pub mod caip;
pub mod config;
pub mod hooks;
#[cfg(feature = "mock")]
pub mod mock;
pub mod rpc;
mod secret;
pub mod sheets;
pub mod summary;
pub mod wallet;
pub mod widgets;

pub use caip::{AccountId, ChainId, Namespace, ParseIdError};
pub use config::{ConfigError, KNOWN_WALLETS, KnownWallet, Web3Config};
pub use hooks::{
    Asset, Balance, BalanceSource, SignStatus, UseChain, UseSign, UseWallet, WalletState,
    provide_wallet, register_balance_source, use_balance, use_chain, use_send_transaction,
    use_sign_message, use_wallet,
};
pub use secret::Secret;
pub use sheets::{TxConfirmSheet, WalletOption, WalletSheet, installed_first};
pub use summary::{
    Amount, BalanceChange, Checks, Severity, Simulation, TxAction, TxSummary, Warning, WarningKind,
};
pub use wallet::{
    ConnectRequest, Connector, ConnectorInfo, EventHub, Peer, Session, SignRequest, SignResponse,
    Status, TransactionPayload, Wallet, WalletEvent, WalletEvents, WatchId, Web3Error,
};
pub use widgets::{
    AccountChip, ConnectButton, NetworkSwitcher, PillStyle, Web3Theme, Web3Variant, chain_name,
    provide_web3_theme,
};
