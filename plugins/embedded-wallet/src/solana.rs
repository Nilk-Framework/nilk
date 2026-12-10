//! Solana signing: messages, and transactions in their wire format.

use ed25519_dalek::{Signer, SigningKey};
use nilk_web3::Web3Error;

/// The address (base58 public key) of `key`.
pub(crate) fn address(key: &SigningKey) -> String {
    nilk_web3::address::solana::encode(key.verifying_key().as_bytes())
}

/// `signMessage`: the 64-byte ed25519 signature of `message`.
pub(crate) fn sign_message(key: &SigningKey, message: &[u8]) -> Vec<u8> {
    key.sign(message).to_bytes().to_vec()
}

/// Signs a serialized transaction (legacy or v0): the signature over its
/// message goes in the slot of the signer `key` is. Other signers' slots
/// are left as they are.
pub(crate) fn sign_transaction(key: &SigningKey, transaction: &[u8]) -> Result<Vec<u8>, Web3Error> {
    let (slots, mut at) = compact_u16(transaction, 0)?;
    let signatures_end = at
        .checked_add(slots * 64)
        .filter(|&end| end < transaction.len())
        .ok_or_else(|| bad("the transaction is cut short"))?;
    let message = &transaction[signatures_end..];
    let signer_index = signer_index(message, key.verifying_key().as_bytes(), slots)?;
    let signature = key.sign(message).to_bytes();
    let mut out = transaction.to_vec();
    at += signer_index * 64;
    out[at..at + 64].copy_from_slice(&signature);
    Ok(out)
}

/// The signature of a signed transaction: its first signature, which is
/// also its id.
pub(crate) fn transaction_id(transaction: &[u8]) -> Result<[u8; 64], Web3Error> {
    let (slots, at) = compact_u16(transaction, 0)?;
    if slots == 0 || transaction.len() < at + 64 {
        return Err(bad("the transaction has no signature"));
    }
    let mut id = [0u8; 64];
    id.copy_from_slice(&transaction[at..at + 64]);
    Ok(id)
}

/// Where `public_key` is among the message's signers.
fn signer_index(message: &[u8], public_key: &[u8; 32], slots: usize) -> Result<usize, Web3Error> {
    // A v0 message starts with 0x80 | version; a legacy one with the header.
    let header = if message.first().is_some_and(|b| b & 0x80 != 0) {
        if message[0] != 0x80 {
            return Err(bad("unknown transaction message version"));
        }
        1
    } else {
        0
    };
    let required = *message
        .get(header)
        .ok_or_else(|| bad("the message is cut short"))? as usize;
    if required != slots {
        return Err(bad(
            "the transaction's signature count doesn't match its message",
        ));
    }
    let (accounts, start) = compact_u16(message, header + 3)?;
    if accounts < required || message.len() < start + accounts * 32 {
        return Err(bad("the message's account list is cut short"));
    }
    (0..required)
        .find(|i| &message[start + i * 32..start + (i + 1) * 32] == public_key)
        .ok_or_else(|| bad("this wallet's account is not a signer of the transaction"))
}

/// Solana's compact-u16 at `at`: the value and where it ends.
fn compact_u16(bytes: &[u8], at: usize) -> Result<(usize, usize), Web3Error> {
    let mut value = 0usize;
    for i in 0..3 {
        let byte = *bytes
            .get(at + i)
            .ok_or_else(|| bad("the transaction is cut short"))?;
        value |= ((byte & 0x7f) as usize) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok((value, at + i + 1));
        }
    }
    Err(bad("bad compact-u16 length"))
}

fn bad(message: &str) -> Web3Error {
    Web3Error::InvalidRequest(message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::solana_key;
    use crate::mnemonic::{phrase_to_entropy, seed};
    use ed25519_dalek::{Signature, Verifier};

    const ABANDON: &str = "abandon abandon abandon abandon abandon abandon abandon abandon \
                           abandon abandon abandon about";

    #[test]
    fn abandon_about_solana_address() {
        // m/44'/501'/0'/0', as Phantom and `solana-keygen` derive it.
        let seed = seed(&phrase_to_entropy(ABANDON).unwrap(), "").unwrap();
        let key = solana_key(seed.as_ref(), 0).unwrap();
        assert_eq!(
            address(&key),
            "HAgk14JpMQLgt6rVgv7cBQFJWFto5Dqxi472uT3DKpqk"
        );
    }

    /// A legacy message with `signers` signers, `key` at `index`.
    fn message(key: &SigningKey, signers: u8, index: usize) -> Vec<u8> {
        let mut m = vec![signers, 0, 1, signers + 1];
        for i in 0..signers as usize {
            if i == index {
                m.extend(key.verifying_key().as_bytes());
            } else {
                m.extend([i as u8 + 1; 32]);
            }
        }
        m.extend([9u8; 32]); // a program
        m.extend([7u8; 32]); // recent blockhash
        m.extend([1, 1, 0, 0]); // one instruction, no accounts, no data
        m
    }

    fn unsigned(message: &[u8], signers: u8) -> Vec<u8> {
        let mut tx = vec![signers];
        tx.resize(1 + 64 * signers as usize, 0);
        tx.extend(message);
        tx
    }

    #[test]
    fn signs_in_the_signers_slot() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let message = message(&key, 2, 1);
        let signed = sign_transaction(&key, &unsigned(&message, 2)).unwrap();
        assert_eq!(&signed[1..65], &[0u8; 64]);
        let signature = Signature::from_slice(&signed[65..129]).unwrap();
        key.verifying_key().verify(&message, &signature).unwrap();
        assert_eq!(&signed[129..], &message[..]);
    }

    #[test]
    fn signs_v0_messages() {
        let key = SigningKey::from_bytes(&[4u8; 32]);
        let mut message = vec![0x80];
        message.extend(super::tests::message(&key, 1, 0));
        message.push(0); // no address table lookups
        let signed = sign_transaction(&key, &unsigned(&message, 1)).unwrap();
        let signature = Signature::from_slice(&signed[1..65]).unwrap();
        key.verifying_key().verify(&message, &signature).unwrap();
        assert_eq!(transaction_id(&signed).unwrap(), signature.to_bytes());
    }

    #[test]
    fn refuses_a_transaction_it_does_not_sign() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let other = SigningKey::from_bytes(&[5u8; 32]);
        let message = message(&other, 1, 0);
        assert!(sign_transaction(&key, &unsigned(&message, 1)).is_err());
        assert!(sign_transaction(&key, &[1, 0]).is_err());
    }

    #[test]
    fn message_signatures_verify() {
        let key = SigningKey::from_bytes(&[6u8; 32]);
        let signature = sign_message(&key, b"hello");
        let signature = Signature::from_slice(&signature).unwrap();
        key.verifying_key().verify(b"hello", &signature).unwrap();
    }
}
