//! The error codes the native side answers with, and how they become
//! [`Web3Error`]s.

use nilk::plugin::PluginError;
use nilk_web3::{ChainId, Web3Error};

/// The error codes of the `nilk.solana_mwa` channel. The ones shared with
/// [`Web3Error`] (`user_rejected`, `timeout`, `cancelled`) keep their
/// meaning.
pub mod code {
    /// No app on the device answers Mobile Wallet Adapter intents.
    pub const WALLET_NOT_INSTALLED: &str = "wallet_not_installed";
    /// The user declined in the wallet.
    pub const USER_REJECTED: &str = "user_rejected";
    /// The wallet no longer accepts the auth token.
    pub const AUTH_FAILED: &str = "auth_failed";
    /// The wallet doesn't serve the cluster asked for.
    pub const CHAIN_NOT_SUPPORTED: &str = "chain_not_supported";
    /// The wallet found a payload it can't sign.
    pub const INVALID_PAYLOADS: &str = "invalid_payloads";
    /// The wallet signed but couldn't send.
    pub const NOT_SUBMITTED: &str = "not_submitted";
    /// More payloads than the wallet takes at once.
    pub const TOO_MANY_PAYLOADS: &str = "too_many_payloads";
    /// The wallet didn't answer in time.
    pub const TIMEOUT: &str = "timeout";
    /// The wallet never connected, or the user left it without answering.
    pub const CANCELLED: &str = "cancelled";
    /// There is no activity to start the wallet from.
    pub const NO_ACTIVITY: &str = "no_activity";
    /// Any other error from the wallet or the client library.
    pub const WALLET_ERROR: &str = "wallet_error";
    /// Mobile Wallet Adapter doesn't exist on this platform (iOS).
    pub const UNSUPPORTED: &str = "unsupported";
}

/// What [`Web3Error::WalletNotInstalled`] names when no wallet answers.
pub const NO_WALLET: &str = "a Mobile Wallet Adapter wallet";

/// The [`Web3Error`] for native error `e`, from a call about `chain`.
pub fn map_error(e: PluginError, chain: &ChainId) -> Web3Error {
    match e.code.as_str() {
        code::WALLET_NOT_INSTALLED => Web3Error::WalletNotInstalled(NO_WALLET.into()),
        code::USER_REJECTED => Web3Error::UserRejected,
        code::AUTH_FAILED => Web3Error::SessionExpired,
        code::CHAIN_NOT_SUPPORTED => Web3Error::UnsupportedChain(chain.clone()),
        code::INVALID_PAYLOADS | code::TOO_MANY_PAYLOADS => Web3Error::InvalidRequest(e.message),
        code::NOT_SUBMITTED => Web3Error::Other(format!(
            "the wallet signed the transaction but could not send it: {}",
            e.message
        )),
        code::TIMEOUT => Web3Error::Timeout,
        code::CANCELLED => Web3Error::Cancelled,
        code::NO_ACTIVITY => {
            Web3Error::Other("there is no activity to open the wallet from".into())
        }
        code::WALLET_ERROR => Web3Error::Other(format!("the wallet failed: {}", e.message)),
        code::UNSUPPORTED | PluginError::UNIMPLEMENTED | PluginError::NO_PLATFORM => {
            Web3Error::Other("Solana Mobile Wallet Adapter is only available on Android".into())
        }
        _ => Web3Error::from(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(code: &str) -> PluginError {
        PluginError::new(code, "detail")
    }

    #[test]
    fn maps_native_codes() {
        let chain = ChainId::SOLANA_DEVNET;
        assert_eq!(
            map_error(err(code::USER_REJECTED), &chain),
            Web3Error::UserRejected
        );
        assert_eq!(
            map_error(err(code::AUTH_FAILED), &chain),
            Web3Error::SessionExpired
        );
        assert_eq!(
            map_error(err(code::CHAIN_NOT_SUPPORTED), &chain),
            Web3Error::UnsupportedChain(ChainId::SOLANA_DEVNET)
        );
        assert_eq!(map_error(err(code::TIMEOUT), &chain), Web3Error::Timeout);
        assert_eq!(
            map_error(err(code::CANCELLED), &chain),
            Web3Error::Cancelled
        );
        assert_eq!(
            map_error(err(code::INVALID_PAYLOADS), &chain),
            Web3Error::InvalidRequest("detail".into())
        );
    }

    #[test]
    fn a_missing_wallet_says_so() {
        let e = map_error(err(code::WALLET_NOT_INSTALLED), &ChainId::SOLANA);
        assert_eq!(e.code(), Web3Error::WALLET_NOT_INSTALLED);
        assert_eq!(
            e.to_string(),
            "a Mobile Wallet Adapter wallet is not installed"
        );
    }

    #[test]
    fn other_platforms_are_unsupported() {
        for c in [
            code::UNSUPPORTED,
            PluginError::UNIMPLEMENTED,
            PluginError::NO_PLATFORM,
        ] {
            let e = map_error(err(c), &ChainId::SOLANA);
            assert!(e.to_string().contains("only available on Android"), "{c}");
        }
    }

    #[test]
    fn unknown_codes_stay_native() {
        let e = map_error(err("weird"), &ChainId::SOLANA);
        assert_eq!(e.code(), "weird");
    }
}
