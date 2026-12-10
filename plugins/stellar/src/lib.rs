//! Stellar for Nilk apps (#60, #61): accounts and balances from Horizon,
//! and payments, trustlines and new accounts, signed by the
//! [`nilk_web3::Wallet`] and submitted to Horizon. Transactions are
//! decoded for the confirmation sheet with [`summarize`] and checked
//! against Horizon with [`simulate`] (#71, #72).
//!
//! ```ignore
//! use nilk_web3::ChainId;
//!
//! nilk_stellar::set_horizon_url(ChainId::STELLAR, "https://horizon.stellar.org");
//! nilk_stellar::register();
//!
//! // In a press handler:
//! let Some(action) = UserAction::current() else { return };
//! let client = HorizonClient::for_chain(from.chain()).unwrap();
//! let payment = nilk_stellar::prepare_payment(
//!     client.clone(), from, to, StellarAsset::Native, parse_amount("10").unwrap(),
//! );
//! spawn_then(nilk_stellar::sign_and_submit(&wallet, action, client, payment), move |r| result.set(Some(r)));
//! ```
//!
//! # The network passphrase
//!
//! A Stellar signature covers the network's passphrase. The Horizon a
//! client talks to is checked against its chain's passphrase before a
//! transaction is built and again before one is submitted, and the
//! account must be on the client's chain: a testnet signature never goes
//! to the public network.

mod balance;
mod horizon;
mod send;
mod summary;
mod xdr;
mod xdr_decode;

pub use balance::{StellarBalances, register, register_with_transport};
pub use horizon::{
    Account, AccountBalance, HorizonClient, Submitted, horizon_url, set_horizon_url,
};
pub use send::{
    prepare, prepare_change_trust, prepare_create_account, prepare_payment, sign_and_submit,
};
pub use summary::{check_transaction, simulate, summarize};
pub use xdr::{Operation, StellarAsset, Transaction};

use nilk_web3::{ChainId, Web3Error};

/// The public network's passphrase.
pub const PUBNET: &str = "Public Global Stellar Network ; September 2015";
/// The test network's passphrase.
pub const TESTNET: &str = "Test SDF Network ; September 2015";
/// The passphrase of a standalone network, such as the `stellar/quickstart`
/// container's `--local` network: chain id `stellar:local`.
pub const LOCAL: &str = "Standalone Network ; February 2017";

/// Stroops in one unit of any asset.
pub const STROOPS_PER_UNIT: i64 = 10_000_000;

/// The passphrase of `chain`.
pub fn passphrase(chain: &ChainId) -> Result<&'static str, Web3Error> {
    match (chain.namespace(), chain.reference()) {
        ("stellar", "pubnet") => Ok(PUBNET),
        ("stellar", "testnet") => Ok(TESTNET),
        ("stellar", "local") => Ok(LOCAL),
        _ => Err(Web3Error::UnsupportedChain(chain.clone())),
    }
}

/// A decimal amount (up to 7 places) in stroops: `"12.5"` is
/// 125 000 000.
///
/// ```
/// assert_eq!(nilk_stellar::parse_amount("12.5").unwrap(), 125_000_000);
/// assert_eq!(nilk_stellar::parse_amount("0.0000001").unwrap(), 1);
/// assert!(nilk_stellar::parse_amount("0.00000001").is_err());
/// ```
pub fn parse_amount(text: &str) -> Result<i64, Web3Error> {
    let bad = || Web3Error::InvalidRequest(format!("not an amount: {text:?}"));
    let (whole, fraction) = text.trim().split_once('.').unwrap_or((text.trim(), ""));
    if whole.is_empty() && fraction.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 7
    {
        return Err(bad());
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().map_err(|_| bad())?
    };
    let fraction: i64 = format!("{fraction:0<7}").parse().map_err(|_| bad())?;
    whole
        .checked_mul(STROOPS_PER_UNIT)
        .and_then(|w| w.checked_add(fraction))
        .ok_or_else(bad)
}

/// Stroops as a decimal amount, without trailing zeros.
///
/// ```
/// assert_eq!(nilk_stellar::format_amount(125_000_000), "12.5");
/// assert_eq!(nilk_stellar::format_amount(1), "0.0000001");
/// ```
pub fn format_amount(stroops: i64) -> String {
    let sign = if stroops < 0 { "-" } else { "" };
    let abs = stroops.unsigned_abs();
    let whole = abs / STROOPS_PER_UNIT as u64;
    let fraction = format!("{:07}", abs % STROOPS_PER_UNIT as u64);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{fraction}")
    }
}
