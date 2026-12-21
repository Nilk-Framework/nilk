//! Authenticated encryption with AES-256-GCM.
//!
//! A [`Key`] seals data so that only someone holding the key can read it,
//! and any change to the sealed bytes, or to the associated data, makes
//! opening fail.
//!
//! ```
//! use nilk_crypto::aead::Key;
//!
//! let key = Key::generate();
//! let sealed = key.seal(b"meet at noon", b"chat/v1");
//! assert_eq!(&key.open(&sealed, b"chat/v1")?[..], b"meet at noon");
//! assert!(key.open(&sealed, b"chat/v2").is_err());
//! # Ok::<(), nilk_crypto::Error>(())
//! ```
//!
//! # The sealed format
//!
//! `nonce (12 bytes) ‖ ciphertext (as long as the plaintext) ‖ tag (16 bytes)`:
//! standard AES-256-GCM with the nonce in front, so any AES-GCM library can
//! open it. CryptoKit's `AES.GCM.SealedBox(combined:)` takes it as is; for
//! Android's `AES/GCM/NoPadding` (a 128-bit `GCMParameterSpec`) and
//! WebCrypto, split off the first 12 bytes and pass them as the IV.
//!
//! # What it guards against
//!
//! - **Nonce reuse:** every seal takes a fresh random nonce; there is no way
//!   to pass one. Random 96-bit nonces are safe for 2³² seals under one key
//!   (NIST SP 800-38D), far more than an app makes; generate a new key
//!   before that.
//! - **Keys left in memory:** a [`Key`] keeps its bytes in one heap buffer,
//!   which it zeroes when dropped, and [`Key::open`] returns the plaintext
//!   in a [`Zeroizing`] buffer. Copies you make yourself, such as
//!   `as_bytes().to_vec()` to store the key, or a `String` made from the
//!   plaintext, are not wiped.
//! - **Mixing up data:** the associated data isn't encrypted but must match
//!   to open. Put what the data is for in it (`b"notes/v1"`, a user id), so
//!   sealed data can't be passed off as something else.
//!
//! It doesn't hide the plaintext's length. And like every GCM, it doesn't
//! commit to its key: someone who crafts sealed data can make one blob that
//! opens under several keys. That doesn't matter for a random key the app
//! holds, its intended use. It does if you open blobs from untrusted
//! sources with a key derived from a password and the sender can see
//! whether opening worked: each try can then test many passwords at once
//! (a "partitioning oracle"). Don't build that.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use zeroize::Zeroizing;

use crate::Error;
use crate::random::try_fill_random;

/// The length of a key: 32 bytes.
pub const KEY_LEN: usize = 32;
/// The length of the nonce at the start of sealed data: 12 bytes.
pub const NONCE_LEN: usize = 12;
/// The length of the tag at the end of sealed data: 16 bytes.
pub const TAG_LEN: usize = 16;
/// How much longer sealed data is than its plaintext: 28 bytes.
pub const OVERHEAD: usize = NONCE_LEN + TAG_LEN;

/// An AES-256-GCM key. Its bytes live in one heap buffer that is zeroed when
/// the key is dropped (moving a `Key` doesn't copy them), and `Debug`
/// doesn't show them.
///
/// Keep it in `nilk-secure-storage` (or behind a biometric with
/// `nilk-local-auth`'s protected values), and the sealed data wherever you
/// like. Make it once, not on every read that finds nothing: see the docs'
/// "Keeping the key" for why a missing key is not always a new one.
#[derive(Clone)]
pub struct Key(Box<Zeroizing<[u8; KEY_LEN]>>);

impl Key {
    /// A new random key.
    ///
    /// # Panics
    ///
    /// If the system's random number generator fails, which doesn't happen
    /// in practice on Android or iOS. [`try_generate`](Self::try_generate)
    /// returns the error instead.
    pub fn generate() -> Key {
        Key::try_generate().expect("the system random number generator failed")
    }

    /// A new random key, or the random number generator's error.
    pub fn try_generate() -> Result<Key, Error> {
        // Filled in place on the heap, so no copy is left on the stack.
        let mut key = Box::new(Zeroizing::new([0; KEY_LEN]));
        try_fill_random(key.as_mut().as_mut())?;
        Ok(Key(key))
    }

    /// The key with these bytes: one from [`as_bytes`](Self::as_bytes), or
    /// from [`pbkdf2_sha256`](crate::pbkdf2_sha256).
    pub fn from_bytes(bytes: &[u8; KEY_LEN]) -> Key {
        let mut key = Box::new(Zeroizing::new([0; KEY_LEN]));
        key.copy_from_slice(bytes);
        Key(key)
    }

    /// The key with these bytes, which must be [`KEY_LEN`] long.
    pub fn from_slice(bytes: &[u8]) -> Result<Key, Error> {
        let bytes: &[u8; KEY_LEN] = bytes.try_into().map_err(|_| Error::Length {
            expected: KEY_LEN,
            got: bytes.len(),
        })?;
        Ok(Key::from_bytes(bytes))
    }

    /// The key's bytes, to store it. Treat them as the key itself: any copy
    /// you make of them is not wiped unless you wrap it in
    /// [`Zeroizing`].
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// Encrypts `plaintext` under a fresh random nonce, and authenticates it
    /// together with `associated_data`. The result is [`OVERHEAD`] bytes
    /// longer than `plaintext` (see the [module docs](self) for the format).
    ///
    /// # Panics
    ///
    /// If the system's random number generator fails (see
    /// [`generate`](Self::generate)). [`try_seal`](Self::try_seal) returns
    /// the error instead.
    pub fn seal(&self, plaintext: &[u8], associated_data: &[u8]) -> Vec<u8> {
        self.try_seal(plaintext, associated_data)
            .expect("the system random number generator failed")
    }

    /// [`seal`](Self::seal), or the random number generator's error.
    pub fn try_seal(&self, plaintext: &[u8], associated_data: &[u8]) -> Result<Vec<u8>, Error> {
        let mut nonce = [0; NONCE_LEN];
        try_fill_random(&mut nonce)?;
        Ok(self.seal_with_nonce(nonce, plaintext, associated_data))
    }

    /// Seals under `nonce`. Private: a caller-chosen nonce is how GCM gets
    /// broken, so only the known-answer tests use it.
    fn seal_with_nonce(
        &self,
        nonce: [u8; NONCE_LEN],
        plaintext: &[u8],
        associated_data: &[u8],
    ) -> Vec<u8> {
        let ciphertext = self
            .cipher()
            .encrypt(
                &nonce.into(),
                Payload {
                    msg: plaintext,
                    aad: associated_data,
                },
            )
            // Only for plaintexts over 64 GiB, which a Vec on a phone can't hold.
            .expect("AES-GCM plaintext too long");
        let mut sealed = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&ciphertext);
        sealed
    }

    /// Decrypts data from [`seal`](Self::seal), if it was sealed with this
    /// key and the same `associated_data`, and hasn't changed since.
    ///
    /// Fails with [`Error::Decrypt`] otherwise, without saying why.
    pub fn open(&self, sealed: &[u8], associated_data: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        if sealed.len() < OVERHEAD {
            return Err(Error::Decrypt);
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at NONCE_LEN");
        self.cipher()
            .decrypt(
                &nonce.into(),
                Payload {
                    msg: ciphertext,
                    aad: associated_data,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Error::Decrypt)
    }

    /// The cipher for this key. Built per call, and wiped on drop (the
    /// `zeroize` feature of aes-gcm), so no expanded key outlives the call.
    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new(<&aes_gcm::Key<Aes256Gcm>>::from(&**self.0))
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    fn key(h: &str) -> Key {
        Key::from_slice(&hex::decode(h).unwrap()).unwrap()
    }

    fn nonce(h: &str) -> [u8; NONCE_LEN] {
        hex::decode(h).unwrap().try_into().unwrap()
    }

    /// Seals with a fixed nonce, checks the result, and opens it again.
    fn known_answer(k: &str, iv: &str, plaintext: &str, aad: &str, ciphertext: &str, tag: &str) {
        let key = key(k);
        let (plaintext, aad) = (hex::decode(plaintext).unwrap(), hex::decode(aad).unwrap());
        let sealed = key.seal_with_nonce(nonce(iv), &plaintext, &aad);
        assert_eq!(hex::encode(&sealed), format!("{iv}{ciphertext}{tag}"));
        assert_eq!(&key.open(&sealed, &aad).unwrap()[..], &plaintext[..]);
    }

    // Test cases 13 to 16 of McGrew and Viega, "The Galois/Counter Mode of
    // Operation (GCM)", its 256-bit-key vectors.

    #[test]
    fn gcm_spec_test_case_13() {
        known_answer(
            &"00".repeat(32),
            &"00".repeat(12),
            "",
            "",
            "",
            "530f8afbc74536b9a963b4f1c4cb738b",
        );
    }

    #[test]
    fn gcm_spec_test_case_14() {
        known_answer(
            &"00".repeat(32),
            &"00".repeat(12),
            &"00".repeat(16),
            "",
            "cea7403d4d606b6e074ec5d3baf39d18",
            "d0d1c8a799996bf0265b98b5d48ab919",
        );
    }

    const K15: &str = "feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308";
    const IV15: &str = "cafebabefacedbaddecaf888";

    #[test]
    fn gcm_spec_test_case_15() {
        known_answer(
            K15,
            IV15,
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
             1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255",
            "",
            "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa\
             8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662898015ad",
            "b094dac5d93471bdec1a502270e3cc6c",
        );
    }

    #[test]
    fn gcm_spec_test_case_16() {
        known_answer(
            K15,
            IV15,
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
             1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
            "feedfacedeadbeeffeedfacedeadbeefabaddad2",
            "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa\
             8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662",
            "76fc6ece0f4e1768cddf8853bb2d551b",
        );
    }

    #[test]
    fn seals_round_trip_with_a_fresh_nonce_each_time() {
        let key = Key::generate();
        for len in [0, 1, 15, 16, 17, 1000] {
            let plaintext = crate::random_bytes(len);
            let a = key.seal(&plaintext, b"ad");
            let b = key.seal(&plaintext, b"ad");
            assert_eq!(a.len(), len + OVERHEAD);
            assert_ne!(a[..NONCE_LEN], b[..NONCE_LEN], "nonces repeat");
            assert_ne!(a, b);
            assert_eq!(&key.open(&a, b"ad").unwrap()[..], &plaintext[..]);
            assert_eq!(&key.open(&b, b"ad").unwrap()[..], &plaintext[..]);
        }
    }

    #[test]
    fn any_changed_bit_fails_to_open() {
        let key = Key::generate();
        let sealed = key.seal(b"attack at dawn", b"ad");
        for i in 0..sealed.len() {
            for bit in 0..8 {
                let mut bad = sealed.clone();
                bad[i] ^= 1 << bit;
                assert_eq!(
                    key.open(&bad, b"ad"),
                    Err(Error::Decrypt),
                    "byte {i} bit {bit}"
                );
            }
        }
    }

    #[test]
    fn the_wrong_key_associated_data_or_length_fails_to_open() {
        let key = Key::generate();
        let sealed = key.seal(b"attack at dawn", b"ad");
        assert_eq!(Key::generate().open(&sealed, b"ad"), Err(Error::Decrypt));
        assert_eq!(key.open(&sealed, b"AD"), Err(Error::Decrypt));
        assert_eq!(key.open(&sealed, b""), Err(Error::Decrypt));
        for len in 0..sealed.len() {
            assert_eq!(
                key.open(&sealed[..len], b"ad"),
                Err(Error::Decrypt),
                "truncated to {len}"
            );
        }
        let mut longer = sealed.clone();
        longer.push(0);
        assert_eq!(key.open(&longer, b"ad"), Err(Error::Decrypt));
    }

    #[test]
    fn keys_round_trip_through_their_bytes_and_hide_them_in_debug() {
        let key = Key::generate();
        let copy = Key::from_slice(key.as_bytes()).unwrap();
        let sealed = key.seal(b"x", b"");
        assert_eq!(&copy.open(&sealed, b"").unwrap()[..], b"x");
        assert_eq!(format!("{key:?}"), "Key(..)");
        assert_eq!(
            Key::from_slice(&[0; 16]).unwrap_err(),
            Error::Length {
                expected: 32,
                got: 16
            }
        );
    }
}
