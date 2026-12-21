//! HMAC and constant-time comparison.

use hmac::{Hmac, KeyInit, Mac};
use subtle::ConstantTimeEq;

/// The HMAC-SHA-256 tag of `message` under `key`. Any key length works;
/// use at least 32 random bytes.
///
/// A tag doesn't stop a message being replayed: to sign requests, put a
/// timestamp or a nonce in the signed message, and reject old or repeated
/// ones.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut mac =
        Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(message);
    mac.finalize().into_bytes().into()
}

/// The HMAC-SHA-512 tag of `message` under `key`. Any key length works;
/// use at least 64 random bytes.
pub fn hmac_sha512(key: &[u8], message: &[u8]) -> [u8; 64] {
    let mut mac =
        Hmac::<sha2::Sha512>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(message);
    mac.finalize().into_bytes().into()
}

/// Whether `tag` is the HMAC-SHA-256 of `message` under `key`, compared in
/// constant time. Prefer this to comparing tags with `==`, which can leak
/// how many leading bytes matched.
pub fn verify_hmac_sha256(key: &[u8], message: &[u8], tag: &[u8]) -> bool {
    constant_time_eq(&hmac_sha256(key, message), tag)
}

/// Whether `tag` is the HMAC-SHA-512 of `message` under `key`, compared in
/// constant time.
pub fn verify_hmac_sha512(key: &[u8], message: &[u8], tag: &[u8]) -> bool {
    constant_time_eq(&hmac_sha512(key, message), tag)
}

/// Whether `a` and `b` are equal, in time that depends only on their
/// lengths, not their contents. Use it to compare MACs, tokens and other
/// secrets. Different lengths are unequal, and the lengths are not hidden.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.ct_eq(b).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_compares_contents_and_lengths() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"ab", b"abc"));
    }

    #[test]
    fn verify_rejects_a_wrong_or_truncated_tag() {
        let tag = hmac_sha256(b"key", b"message");
        assert!(verify_hmac_sha256(b"key", b"message", &tag));
        assert!(!verify_hmac_sha256(b"key", b"message", &tag[..16]));
        assert!(!verify_hmac_sha256(b"key", b"message", b""));
        assert!(!verify_hmac_sha256(b"other", b"message", &tag));
        let mut bad = tag;
        bad[31] ^= 1;
        assert!(!verify_hmac_sha256(b"key", b"message", &bad));

        let tag = hmac_sha512(b"key", b"message");
        assert!(verify_hmac_sha512(b"key", b"message", &tag));
        assert!(!verify_hmac_sha512(b"key", b"massage", &tag));
    }
}
