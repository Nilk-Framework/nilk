//! An experimental, opt-in wallet whose keys live on the device, as a
//! `nilk-web3` [`Connector`](nilk_web3::Connector) with id `"embedded"`.
//!
//! ```ignore
//! use nilk_embedded_wallet::EmbeddedWallet;
//! use nilk_web3::Wallet;
//!
//! let embedded = EmbeddedWallet::new();
//! embedded.set_rpc_url(nilk_web3::ChainId::ETHEREUM_SEPOLIA, "https://rpc.example.com");
//! Wallet::global().add_connector(embedded.clone());
//! // Connecting creates a wallet if there is none. Show the recovery
//! // phrase (behind `secure_screen(true)`) so the user can back it up.
//! ```
//!
//! **Experimental.** Read `docs/embedded-wallet-design.md` before
//! shipping it: what it protects against and what it doesn't.
//!
//! - The recovery phrase's entropy is encrypted with XChaCha20-Poly1305
//!   under a random data key; a hardware key (Android Keystore, StrongBox
//!   when available, or the iOS Secure Enclave) wraps the data key and
//!   only unwraps it after a biometric or passcode prompt.
//! - Every signature unlocks, derives the key, signs and wipes it.
//! - Derivation: EVM `m/44'/60'/0'/0/n`, Solana `m/44'/501'/n'/0'`,
//!   Stellar `m/44'/148'/n'` (SEP-5).
//! - Signing: `personal_sign`, EIP-712 and EIP-1559 on EVM chains;
//!   messages and transactions on Solana; transaction envelopes and
//!   SEP-53 messages on Stellar.
//!
//! [`KeyStore`] and [`Storage`] abstract the device; the `fake` feature
//! adds in-memory ones for host tests.

mod derive;
mod encoding;
mod envelope;
mod evm;
pub mod keystore;
mod mnemonic;
mod solana;
mod stellar;
pub mod storage;
mod wallet;

use nilk::plugin::Call;

#[cfg(any(test, feature = "fake"))]
pub use keystore::MemoryKeyStore;
pub use keystore::{ChannelKeyStore, DeviceStatus, KeyStore, UnlockPrompt};
#[cfg(any(test, feature = "fake"))]
pub use storage::MemoryStorage;
pub use storage::{SecureStorage, Storage};
pub use wallet::{Addresses, EmbeddedWallet, ID};

/// Turns screenshot and screen-recording protection on or off for the
/// app's window: `FLAG_SECURE` on Android; on iOS, a cover over the app
/// in the app switcher (iOS can't block screenshots). Turn it on before
/// showing a recovery phrase and off when leaving that screen.
pub fn secure_screen(on: bool) -> Call<()> {
    keystore::CHANNEL.call("secure_screen", &on)
}
