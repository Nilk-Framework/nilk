//! WalletConnect v2's cryptography: topics, key agreement, the encrypted
//! envelopes messages travel in, and the relay's sign-in token.
//!
//! - A **topic** is the hex SHA-256 of a symmetric key.
//! - **Key agreement** is X25519, then HKDF-SHA256 (no salt, no info)
//!   to a 32-byte symmetric key.
//! - An **envelope** is `type || iv || ChaCha20-Poly1305(message)`,
//!   base64. Type 0 is for peers that know each other's key; type 1
//!   carries the sender's public key before the iv.
//! - The relay takes a JWT signed with Ed25519 by a key the app keeps,
//!   named as a `did:key`.

use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::Signer as _;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::encoding::from_hex;

/// Lowercase hex without `0x`, as WalletConnect writes topics, keys and
/// the `symKey` of a pairing URI.
fn hex(bytes: &[u8]) -> String {
    let prefixed = crate::encoding::hex(bytes);
    prefixed[2..].to_owned()
}

/// Why a message couldn't be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CryptoError {
    /// Not base64, or shorter than an envelope.
    Malformed,
    /// An envelope type this client doesn't know.
    UnknownType(u8),
    /// The key is wrong or the message was changed.
    Decrypt,
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CryptoError::Malformed => f.write_str("malformed envelope"),
            CryptoError::UnknownType(t) => write!(f, "unknown envelope type {t}"),
            CryptoError::Decrypt => f.write_str("envelope did not decrypt"),
        }
    }
}

/// `n` random bytes from the operating system.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the OS random source");
    bytes
}

/// A 32-byte symmetric key, wiped when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct SymKey(Zeroizing<[u8; 32]>);

impl std::fmt::Debug for SymKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SymKey(…)")
    }
}

impl SymKey {
    /// A new random key.
    pub fn generate() -> SymKey {
        SymKey(Zeroizing::new(random()))
    }

    pub fn from_bytes(bytes: [u8; 32]) -> SymKey {
        SymKey(Zeroizing::new(bytes))
    }

    /// From 64 hex digits.
    pub fn from_hex(text: &str) -> Option<SymKey> {
        let bytes = Zeroizing::new(from_hex(text)?);
        let array: [u8; 32] = bytes.as_slice().try_into().ok()?;
        Some(SymKey::from_bytes(array))
    }

    pub fn to_hex(&self) -> String {
        hex(&self.0[..])
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The topic messages under this key are published on.
    pub fn topic(&self) -> String {
        hex(&Sha256::digest(&self.0[..]))
    }
}

/// An X25519 key pair, for agreeing on a session key.
pub struct KeyPair {
    secret: x25519_dalek::StaticSecret,
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeyPair({})", self.public_hex())
    }
}

impl KeyPair {
    pub fn generate() -> KeyPair {
        KeyPair::from_secret(random())
    }

    pub fn from_secret(bytes: [u8; 32]) -> KeyPair {
        KeyPair {
            secret: x25519_dalek::StaticSecret::from(bytes),
        }
    }

    /// The secret, to store. Wiped when the returned value is dropped.
    pub fn secret_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.secret.to_bytes())
    }

    pub fn public(&self) -> [u8; 32] {
        x25519_dalek::PublicKey::from(&self.secret).to_bytes()
    }

    pub fn public_hex(&self) -> String {
        hex(&self.public())
    }

    /// The symmetric key shared with the holder of `peer_public`.
    pub fn agree(&self, peer_public: &[u8; 32]) -> SymKey {
        let shared = Zeroizing::new(
            self.secret
                .diffie_hellman(&x25519_dalek::PublicKey::from(*peer_public))
                .to_bytes(),
        );
        let hk = hkdf::Hkdf::<Sha256>::new(None, &shared[..]);
        let mut key = Zeroizing::new([0u8; 32]);
        hk.expand(&[], &mut key[..])
            .expect("32 bytes is a valid HKDF length");
        SymKey(key)
    }

    /// [`agree`](Self::agree) with a public key in hex.
    pub fn agree_hex(&self, peer_public: &str) -> Option<SymKey> {
        let bytes: [u8; 32] = from_hex(peer_public)?.try_into().ok()?;
        Some(self.agree(&bytes))
    }
}

const TYPE_0: u8 = 0;
const TYPE_1: u8 = 1;
const IV_LEN: usize = 12;

/// Seals `message` for peers who share `key` (a type 0 envelope).
pub fn seal(key: &SymKey, message: &[u8]) -> String {
    let iv: [u8; IV_LEN] = random();
    let mut out = vec![TYPE_0];
    out.extend_from_slice(&iv);
    out.extend_from_slice(&encrypt(key, &iv, message));
    base64::engine::general_purpose::STANDARD.encode(out)
}

/// Seals `message` with the sender's public key in front (type 1), for a
/// peer that doesn't know it yet.
pub fn seal_type1(key: &SymKey, sender_public: &[u8; 32], message: &[u8]) -> String {
    let iv: [u8; IV_LEN] = random();
    let mut out = vec![TYPE_1];
    out.extend_from_slice(sender_public);
    out.extend_from_slice(&iv);
    out.extend_from_slice(&encrypt(key, &iv, message));
    base64::engine::general_purpose::STANDARD.encode(out)
}

/// A received envelope, before decryption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// For type 1: the sender's X25519 public key.
    pub sender_public: Option<[u8; 32]>,
    iv: [u8; IV_LEN],
    sealed: Vec<u8>,
}

impl Envelope {
    /// Reads the base64 text of an envelope.
    pub fn parse(text: &str) -> Result<Envelope, CryptoError> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text)
            .map_err(|_| CryptoError::Malformed)?;
        let (&kind, rest) = bytes.split_first().ok_or(CryptoError::Malformed)?;
        let (sender_public, rest) = match kind {
            TYPE_0 => (None, rest),
            TYPE_1 => {
                if rest.len() < 32 {
                    return Err(CryptoError::Malformed);
                }
                let (key, rest) = rest.split_at(32);
                (Some(key.try_into().expect("32 bytes")), rest)
            }
            other => return Err(CryptoError::UnknownType(other)),
        };
        // The tag alone is 16 bytes.
        if rest.len() < IV_LEN + 16 {
            return Err(CryptoError::Malformed);
        }
        let (iv, sealed) = rest.split_at(IV_LEN);
        Ok(Envelope {
            sender_public,
            iv: iv.try_into().expect("12 bytes"),
            sealed: sealed.to_vec(),
        })
    }

    /// Decrypts with `key`.
    pub fn open(&self, key: &SymKey) -> Result<Vec<u8>, CryptoError> {
        let cipher = ChaCha20Poly1305::new(<&Key>::from(key.as_bytes()));
        cipher
            .decrypt(<&Nonce>::from(&self.iv), self.sealed.as_slice())
            .map_err(|_| CryptoError::Decrypt)
    }
}

/// Opens a type 0 envelope with `key`.
pub fn open(key: &SymKey, text: &str) -> Result<Vec<u8>, CryptoError> {
    Envelope::parse(text)?.open(key)
}

fn encrypt(key: &SymKey, iv: &[u8; IV_LEN], message: &[u8]) -> Vec<u8> {
    let cipher = ChaCha20Poly1305::new(<&Key>::from(key.as_bytes()));
    cipher
        .encrypt(<&Nonce>::from(iv), message)
        .expect("ChaCha20-Poly1305 encrypts any length here")
}

// ---------------------------------------------------------------------------
// Relay authentication

/// The app's identity at the relay: an Ed25519 key, kept across launches
/// so the relay sees one client.
pub struct ClientKey {
    signing: ed25519_dalek::SigningKey,
}

impl std::fmt::Debug for ClientKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ClientKey({})", self.did())
    }
}

impl ClientKey {
    pub fn generate() -> ClientKey {
        ClientKey::from_seed(random())
    }

    pub fn from_seed(seed: [u8; 32]) -> ClientKey {
        ClientKey {
            signing: ed25519_dalek::SigningKey::from_bytes(&seed),
        }
    }

    /// The seed, to store. Wiped when the returned value is dropped.
    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.signing.to_bytes())
    }

    /// `did:key:z…`: multicodec `0xed01` and the public key, base58btc.
    pub fn did(&self) -> String {
        let mut bytes = vec![0xed, 0x01];
        bytes.extend_from_slice(self.signing.verifying_key().as_bytes());
        format!(
            "did:key:z{}",
            nilk_web3::address::solana::encode_base58(&bytes)
        )
    }

    /// A JWT for `aud` (the relay URL), valid for a day from `now`.
    pub fn relay_token(&self, aud: &str, now: u64) -> String {
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let header = b64.encode(br#"{"alg":"EdDSA","typ":"JWT"}"#);
        let claims = serde_json::json!({
            "iss": self.did(),
            "sub": hex(&random::<32>()),
            "aud": aud,
            "iat": now,
            "exp": now + 86_400,
        });
        let claims = b64.encode(claims.to_string());
        let data = format!("{header}.{claims}");
        let signature = self.signing.sign(data.as_bytes());
        format!("{data}.{}", b64.encode(signature.to_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelopes_round_trip() {
        let key = SymKey::generate();
        let sealed = seal(&key, b"{\"id\":1}");
        assert_eq!(open(&key, &sealed).unwrap(), b"{\"id\":1}");
        assert_eq!(
            open(&SymKey::generate(), &sealed),
            Err(CryptoError::Decrypt)
        );
    }

    #[test]
    fn type1_carries_the_sender_key() {
        let key = SymKey::generate();
        let sender = KeyPair::generate();
        let sealed = seal_type1(&key, &sender.public(), b"hi");
        let envelope = Envelope::parse(&sealed).unwrap();
        assert_eq!(envelope.sender_public, Some(sender.public()));
        assert_eq!(envelope.open(&key).unwrap(), b"hi");
    }

    #[test]
    fn both_sides_agree_on_the_session_key() {
        let app = KeyPair::generate();
        let wallet = KeyPair::generate();
        let a = app.agree(&wallet.public());
        let b = wallet.agree(&app.public());
        assert_eq!(a, b);
        assert_eq!(a.topic(), b.topic());
        assert_eq!(a.topic().len(), 64);
    }

    #[test]
    fn rejects_short_and_unknown_envelopes() {
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        assert_eq!(
            Envelope::parse(&b64(&[0, 1, 2])),
            Err(CryptoError::Malformed)
        );
        assert_eq!(
            Envelope::parse(&b64(&[7; 40])),
            Err(CryptoError::UnknownType(7))
        );
        assert_eq!(Envelope::parse("not base64!"), Err(CryptoError::Malformed));
    }

    #[test]
    fn relay_token_is_a_signed_jwt() {
        use ed25519_dalek::Verifier as _;
        let key = ClientKey::from_seed([7; 32]);
        assert!(key.did().starts_with("did:key:z6Mk"));
        let token = key.relay_token("wss://relay.walletconnect.org", 1_700_000_000);
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let claims: serde_json::Value =
            serde_json::from_slice(&b64.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["iss"], key.did());
        assert_eq!(claims["exp"], 1_700_086_400u64);
        let signature =
            ed25519_dalek::Signature::from_slice(&b64.decode(parts[2]).unwrap()).unwrap();
        key.signing
            .verifying_key()
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
            .unwrap();
    }
}
