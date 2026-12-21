//! Everyday cryptography for Nilk apps: secure random bytes and UUIDs,
//! SHA-256 and SHA-512, HMAC, constant-time comparison, PBKDF2 and
//! AES-256-GCM.
//!
//! It is pure Rust on audited [RustCrypto](https://github.com/RustCrypto)
//! crates, so it works the same on Android, iOS and in host tests, with no
//! native code.
//!
//! ```
//! let id = nilk_crypto::uuid_v4();
//! let digest = nilk_crypto::sha256(b"hello");
//! assert_eq!(
//!     nilk_crypto::hex::encode(digest),
//!     "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
//! );
//!
//! let tag = nilk_crypto::hmac_sha256(b"key", b"message");
//! assert!(nilk_crypto::verify_hmac_sha256(b"key", b"message", &tag));
//!
//! let key = nilk_crypto::aead::Key::generate();
//! let sealed = key.seal(b"a note", b"notes/v1");
//! let opened = key.open(&sealed, b"notes/v1")?;
//! assert_eq!(&opened[..], b"a note");
//! # Ok::<(), nilk_crypto::Error>(())
//! ```
//!
//! # Which tool for which secret
//!
//! - **This crate** computes: hashes, MACs, key derivation, and encryption
//!   of data you then keep wherever you like (a file, `nilk-storage`, a
//!   server).
//! - **`nilk-secure-storage`** keeps small secrets at rest, such as a token
//!   or the [`aead::Key`] that encrypts a larger blob. The system holds them
//!   (Keystore, Keychain), not the app.
//! - **`nilk-local-auth` protected values** keep a secret behind a
//!   fingerprint or face: the system only releases it after a biometric
//!   check.
//!
//! # Out of scope
//!
//! No signatures or elliptic curves (the web3 plugins cover ed25519 and
//! secp256k1), and no raw block-cipher modes such as ECB or CBC.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod aead;
mod error;
mod hash;
pub mod hex;
mod kdf;
mod mac;
mod random;

pub use error::Error;
pub use hash::{Sha256, Sha512, sha256, sha512};
pub use kdf::pbkdf2_sha256;
pub use mac::{constant_time_eq, hmac_sha256, hmac_sha512, verify_hmac_sha256, verify_hmac_sha512};
pub use random::{fill_random, random_bytes, try_fill_random, try_random_bytes, uuid_v4};
pub use uuid::Uuid;
pub use zeroize::Zeroizing;
