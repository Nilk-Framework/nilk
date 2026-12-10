//! Envelope encryption: a random data key encrypts the wallet's entropy
//! with XChaCha20-Poly1305; the hardware key wraps the data key.

use std::collections::BTreeMap;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use nilk_web3::Web3Error;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::Addresses;
use crate::encoding::{from_hex, hex};

/// The record's format version.
pub(crate) const VERSION: u32 = 1;

/// Binds the ciphertext to this use and version.
const AAD: &[u8] = b"nilk.embedded_wallet/v1/entropy";

/// What the wallet stores in secure storage. Nothing in it is a secret
/// on its own: the entropy is encrypted, the data key is wrapped by a
/// key that never leaves the hardware, and the addresses are public.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub(crate) version: u32,
    /// The data key, wrapped by the hardware key (hex).
    pub(crate) wrapped_key: String,
    /// The XChaCha20 nonce (hex, 24 bytes).
    pub(crate) nonce: String,
    /// The encrypted entropy and its tag (hex).
    pub(crate) ciphertext: String,
    /// Public addresses by account index, so connecting needs no unlock.
    #[serde(default)]
    pub(crate) addresses: BTreeMap<u32, Addresses>,
}

impl Record {
    /// Encodes the record for storage.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a record always encodes")
    }

    /// Decodes a stored record.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Record, Web3Error> {
        let record: Record = serde_json::from_slice(bytes)
            .map_err(|e| Web3Error::Other(format!("the stored wallet is damaged: {e}")))?;
        if record.version != VERSION {
            return Err(Web3Error::Other(format!(
                "the stored wallet has format version {}, this build reads {VERSION}",
                record.version
            )));
        }
        Ok(record)
    }

    /// The wrapped data key, as bytes.
    pub(crate) fn wrapped_key(&self) -> Result<Vec<u8>, Web3Error> {
        from_hex(&self.wrapped_key).ok_or_else(damaged)
    }
}

fn damaged() -> Web3Error {
    Web3Error::Other("the stored wallet is damaged".into())
}

/// A new random 32-byte data key.
pub(crate) fn new_data_key() -> Result<Zeroizing<[u8; 32]>, Web3Error> {
    let mut key = Zeroizing::new([0u8; 32]);
    getrandom::fill(key.as_mut())
        .map_err(|e| Web3Error::Other(format!("no random numbers: {e}")))?;
    Ok(key)
}

/// Encrypts `entropy` under `data_key`: the nonce and the ciphertext.
pub(crate) fn seal(data_key: &[u8; 32], entropy: &[u8]) -> Result<([u8; 24], Vec<u8>), Web3Error> {
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce).map_err(|e| Web3Error::Other(format!("no random numbers: {e}")))?;
    let cipher = XChaCha20Poly1305::new(<&Key>::from(data_key));
    let ciphertext = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: entropy,
                aad: AAD,
            },
        )
        .map_err(|_| Web3Error::Other("encryption failed".into()))?;
    Ok((nonce, ciphertext))
}

/// Decrypts the entropy in `record` with `data_key`.
pub(crate) fn open(record: &Record, data_key: &[u8; 32]) -> Result<Zeroizing<Vec<u8>>, Web3Error> {
    let nonce: [u8; 24] = from_hex(&record.nonce)
        .and_then(|n| n.try_into().ok())
        .ok_or_else(damaged)?;
    let ciphertext = from_hex(&record.ciphertext).ok_or_else(damaged)?;
    let cipher = XChaCha20Poly1305::new(<&Key>::from(data_key));
    cipher
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &ciphertext,
                aad: AAD,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Web3Error::Other("the wallet did not decrypt: wrong key or damaged".into()))
}

/// A record for `entropy`, sealed under `data_key`, whose wrapped form
/// is `wrapped_key`.
pub(crate) fn record(
    data_key: &[u8; 32],
    wrapped_key: &[u8],
    entropy: &[u8],
    addresses: BTreeMap<u32, Addresses>,
) -> Result<Record, Web3Error> {
    let (nonce, ciphertext) = seal(data_key, entropy)?;
    Ok(Record {
        version: VERSION,
        wrapped_key: hex(wrapped_key),
        nonce: hex(&nonce),
        ciphertext: hex(&ciphertext),
        addresses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens() {
        let key = new_data_key().unwrap();
        let record = record(&key, b"wrapped", &[42u8; 32], BTreeMap::new()).unwrap();
        let back = Record::from_bytes(&record.to_bytes()).unwrap();
        assert_eq!(back, record);
        assert_eq!(*open(&back, &key).unwrap(), vec![42u8; 32]);
        assert_eq!(back.wrapped_key().unwrap(), b"wrapped");
    }

    #[test]
    fn a_wrong_key_or_a_changed_byte_fails() {
        let key = new_data_key().unwrap();
        let mut record = record(&key, b"w", &[1u8; 16], BTreeMap::new()).unwrap();
        assert!(open(&record, &[0u8; 32]).is_err());
        let mut ciphertext = from_hex(&record.ciphertext).unwrap();
        ciphertext[0] ^= 1;
        record.ciphertext = hex(&ciphertext);
        assert!(open(&record, &key).is_err());
    }

    #[test]
    fn nonces_differ() {
        let key = new_data_key().unwrap();
        let (a, _) = seal(&key, b"x").unwrap();
        let (b, _) = seal(&key, b"x").unwrap();
        assert_ne!(a, b);
    }
}
