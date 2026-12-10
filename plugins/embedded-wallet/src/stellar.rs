//! Stellar signing: transaction envelopes and SEP-53 messages.

use ed25519_dalek::{Signer, SigningKey};
use nilk_web3::address::stellar::{StellarAccount, encode};
use nilk_web3::{ChainId, Web3Error};
use sha2::{Digest, Sha256};

/// The public network's passphrase.
pub const PUBNET: &str = "Public Global Stellar Network ; September 2015";
/// The test network's passphrase.
pub const TESTNET: &str = "Test SDF Network ; September 2015";

const ENVELOPE_TYPE_TX: u32 = 2;
/// The most signatures an envelope can carry.
const MAX_SIGNATURES: usize = 20;
/// A decorated signature: a 4-byte hint, then a 64-byte signature as
/// variable-length opaque data (4-byte length).
const DECORATED_LEN: usize = 4 + 4 + 64;

/// The passphrase of `chain` (`stellar:pubnet` or `stellar:testnet`).
pub(crate) fn passphrase(chain: &ChainId) -> Result<&'static str, Web3Error> {
    match (chain.namespace(), chain.reference()) {
        ("stellar", "pubnet") => Ok(PUBNET),
        ("stellar", "testnet") => Ok(TESTNET),
        _ => Err(Web3Error::UnsupportedChain(chain.clone())),
    }
}

/// The `G…` address of `key`.
pub(crate) fn address(key: &SigningKey) -> String {
    encode(&StellarAccount::Account(key.verifying_key().to_bytes()))
}

/// SEP-53: the signature of `SHA-256("Stellar Signed Message:\n" ‖ message)`.
pub(crate) fn sign_message(key: &SigningKey, message: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(b"Stellar Signed Message:\n");
    hasher.update(message);
    let hash: [u8; 32] = hasher.finalize().into();
    key.sign(&hash).to_bytes().to_vec()
}

/// Signs a v1 `TransactionEnvelope` (XDR) on the network with
/// `passphrase`, and returns it with the decorated signature added.
///
/// The envelope is `ENVELOPE_TYPE_TX ‖ Transaction ‖ signatures`. The
/// transaction's end is found from the signature list at the end, which
/// has a fixed shape (up to 20 entries of 72 bytes).
pub(crate) fn sign_envelope(
    key: &SigningKey,
    envelope: &[u8],
    passphrase: &str,
) -> Result<Vec<u8>, Web3Error> {
    let (kind, _) = u32_at(envelope, 0)?;
    if kind != ENVELOPE_TYPE_TX {
        return Err(Web3Error::InvalidRequest(
            "only v1 transaction envelopes are signed (not v0 or fee bumps)".into(),
        ));
    }
    let (tx_end, count) = signatures_start(envelope)?;
    if count == MAX_SIGNATURES {
        return Err(Web3Error::InvalidRequest(
            "the envelope already has 20 signatures".into(),
        ));
    }
    let transaction = &envelope[4..tx_end];
    let hash = transaction_hash(transaction, passphrase);
    let signature = key.sign(&hash).to_bytes();
    let public = key.verifying_key().to_bytes();

    let mut out = Vec::with_capacity(envelope.len() + DECORATED_LEN);
    out.extend(&envelope[..tx_end]);
    out.extend((count as u32 + 1).to_be_bytes());
    out.extend(&envelope[tx_end + 4..]);
    out.extend(&public[28..]); // hint: the key's last 4 bytes
    out.extend(64u32.to_be_bytes());
    out.extend(signature);
    Ok(out)
}

/// `SHA-256(SHA-256(passphrase) ‖ ENVELOPE_TYPE_TX ‖ transaction)`.
pub(crate) fn transaction_hash(transaction: &[u8], passphrase: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(Sha256::digest(passphrase.as_bytes()));
    hasher.update(ENVELOPE_TYPE_TX.to_be_bytes());
    hasher.update(transaction);
    hasher.finalize().into()
}

/// Where the signature list starts, and how many signatures it has: the
/// smallest count for which the tail of the envelope is a well-formed
/// list of that many 64-byte decorated signatures.
fn signatures_start(envelope: &[u8]) -> Result<(usize, usize), Web3Error> {
    for count in 0..=MAX_SIGNATURES {
        let tail = 4 + count * DECORATED_LEN;
        // The transaction itself is at least a few dozen bytes.
        let Some(start) = envelope.len().checked_sub(tail).filter(|&s| s > 4 + 32) else {
            break;
        };
        let (n, _) = u32_at(envelope, start)?;
        if n as usize != count {
            continue;
        }
        let shaped = (0..count).all(|i| {
            let entry = start + 4 + i * DECORATED_LEN;
            u32_at(envelope, entry + 4).is_ok_and(|(len, _)| len == 64)
        });
        if shaped {
            return Ok((start, count));
        }
    }
    Err(Web3Error::InvalidRequest(
        "not a Stellar transaction envelope".into(),
    ))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<(u32, usize), Web3Error> {
    let word = bytes
        .get(at..at + 4)
        .ok_or_else(|| Web3Error::InvalidRequest("the envelope is cut short".into()))?;
    Ok((
        u32::from_be_bytes(word.try_into().expect("4 bytes")),
        at + 4,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive::stellar_key;
    use crate::encoding::{from_hex, hex};
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use ed25519_dalek::{Signature, Verifier};

    /// A raw ed25519 seed from an `S…` strkey (test helper).
    fn secret_seed(strkey: &str) -> [u8; 32] {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let mut bits = 0u64;
        let mut n = 0;
        let mut out = Vec::new();
        for c in strkey.bytes() {
            let v = ALPHABET.iter().position(|&a| a == c).unwrap() as u64;
            bits = (bits << 5) | v;
            n += 5;
            if n >= 8 {
                n -= 8;
                out.push((bits >> n) as u8);
            }
        }
        assert_eq!(out[0], 18 << 3, "an S… key");
        out[1..33].try_into().unwrap()
    }

    #[test]
    fn sep5_test_1() {
        // SEP-0005, test 1: "illness spike retreat …".
        let seed = from_hex(
            "e4a5a632e70943ae7f07659df1332160937fad82587216a4c64315a0fb39497e\
             e4a01f76ddab4cba68147977f3a147b6ad584c41808e8238a07f6cc4b582f186",
        )
        .unwrap();
        let entropy = crate::mnemonic::phrase_to_entropy(
            "illness spike retreat truth genius clock brain pass fit cave bargain toe",
        )
        .unwrap();
        assert_eq!(*crate::mnemonic::seed(&entropy, "").unwrap(), seed[..]);
        let expected = [
            (
                "GDRXE2BQUC3AZNPVFSCEZ76NJ3WWL25FYFK6RGZGIEKWE4SOOHSUJUJ6",
                "SBGWSG6BTNCKCOB3DIFBGCVMUPQFYPA2G4O34RMTB343OYPXU5DJDVMN",
            ),
            (
                "GBAW5XGWORWVFE2XTJYDTLDHXTY2Q2MO73HYCGB3XMFMQ562Q2W2GJQX",
                "SCEPFFWGAG5P2VX5DHIYK3XEMZYLTYWIPWYEKXFHSK25RVMIUNJ7CTIS",
            ),
            (
                "GAY5PRAHJ2HIYBYCLZXTHID6SPVELOOYH2LBPH3LD4RUMXUW3DOYTLXW",
                "SDAILLEZCSA67DUEP3XUPZJ7NYG7KGVRM46XA7K5QWWUIGADUZCZWTJP",
            ),
        ];
        for (n, (public, secret)) in expected.iter().enumerate() {
            let key = stellar_key(&seed, n as u32).unwrap();
            assert_eq!(address(&key), *public);
            assert_eq!(key.to_bytes(), secret_seed(secret));
        }
    }

    #[test]
    fn sep5_test_3_24_words() {
        let entropy = crate::mnemonic::phrase_to_entropy(
            "bench hurt jump file august wise shallow faculty impulse spring exact slush \
             thunder author capable act festival slice deposit sauce coconut afford frown better",
        )
        .unwrap();
        let seed = crate::mnemonic::seed(&entropy, "").unwrap();
        let key = stellar_key(seed.as_ref(), 0).unwrap();
        assert_eq!(
            address(&key),
            "GC3MMSXBWHL6CPOAVERSJITX7BH76YU252WGLUOM5CJX3E7UCYZBTPJQ"
        );
    }

    #[test]
    fn sep53_vectors() {
        let key = SigningKey::from_bytes(&secret_seed(
            "SAKICEVQLYWGSOJS4WW7HZJWAHZVEEBS527LHK5V4MLJALYKICQCJXMW",
        ));
        assert_eq!(
            address(&key),
            "GBXFXNDLV4LSWA4VB7YIL5GBD7BVNR22SGBTDKMO2SBZZHDXSKZYCP7L"
        );
        let cases: [(&[u8], &str); 3] = [
            (
                b"Hello, World!",
                "fO5dbYhXUhBMhe6kId/cuVq/AfEnHRHEvsP8vXh03M1uLpi5e46yO2Q8rEBzu3feXQewcQE5GArp88u6ePK6BA==",
            ),
            (
                "こんにちは、世界！".as_bytes(),
                "CDU265Xs8y3OWbB/56H9jPgUss5G9A0qFuTqH2zs2YDgTm+++dIfmAEceFqB7bhfN3am59lCtDXrCtwH2k1GBA==",
            ),
            (
                &STANDARD
                    .decode("2zZDP1sa1BVBfLP7TeeMk3sUbaxAkUhBhDiNdrksaFo=")
                    .unwrap(),
                "VA1+7hefNwv2NKScH6n+Sljj15kLAge+M2wE7fzFOf+L0MMbssA1mwfJZRyyrhBORQRle10X1Dxpx+UOI4EbDQ==",
            ),
        ];
        for (message, signature) in cases {
            assert_eq!(STANDARD.encode(sign_message(&key, message)), signature);
        }
    }

    /// An unsigned envelope around a made-up transaction body.
    fn envelope(signatures: u32) -> Vec<u8> {
        let mut e = ENVELOPE_TYPE_TX.to_be_bytes().to_vec();
        e.extend([0u8; 4]); // KEY_TYPE_ED25519
        e.extend([0x11u8; 32]); // source
        e.extend(100u32.to_be_bytes()); // fee
        e.extend([0u8; 8]); // sequence
        e.extend([0u8; 4 * 4]); // no preconditions, memo, ops, ext
        e.extend(signatures.to_be_bytes());
        for _ in 0..signatures {
            e.extend([1, 2, 3, 4]);
            e.extend(64u32.to_be_bytes());
            e.extend([0x55u8; 64]);
        }
        e
    }

    #[test]
    fn signs_an_envelope_and_appends_a_decorated_signature() {
        let key = SigningKey::from_bytes(&[8u8; 32]);
        for existing in [0u32, 1] {
            let unsigned = envelope(existing);
            let signed = sign_envelope(&key, &unsigned, TESTNET).unwrap();
            assert_eq!(signed.len(), unsigned.len() + DECORATED_LEN);
            let tx_end = unsigned.len() - 4 - existing as usize * DECORATED_LEN;
            assert_eq!(&signed[tx_end..tx_end + 4], &(existing + 1).to_be_bytes());
            let tail = &signed[signed.len() - DECORATED_LEN..];
            assert_eq!(&tail[..4], &key.verifying_key().to_bytes()[28..]);
            let hash = transaction_hash(&unsigned[4..tx_end], TESTNET);
            let signature = Signature::from_slice(&tail[8..]).unwrap();
            key.verifying_key().verify(&hash, &signature).unwrap();
        }
    }

    #[test]
    fn the_hash_depends_on_the_network() {
        assert_ne!(
            hex(&transaction_hash(b"tx", PUBNET)),
            hex(&transaction_hash(b"tx", TESTNET))
        );
    }

    #[test]
    fn refuses_other_envelopes() {
        let key = SigningKey::from_bytes(&[8u8; 32]);
        let mut fee_bump = envelope(0);
        fee_bump[3] = 5;
        assert!(sign_envelope(&key, &fee_bump, TESTNET).is_err());
        assert!(sign_envelope(&key, &[0, 0, 0, 2], TESTNET).is_err());
    }
}
