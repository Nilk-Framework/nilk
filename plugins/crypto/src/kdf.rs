//! Keys from passwords.

use zeroize::Zeroizing;

/// A 32-byte key derived from `password` and `salt` with PBKDF2-HMAC-SHA-256
/// and `rounds` iterations. The returned key is wiped from memory when
/// dropped; the password you pass, and PBKDF2's working state, are not.
///
/// - Use a random salt of at least 16 bytes per password
///   ([`random_bytes`](crate::random_bytes)), and store it next to what the
///   key protects. The salt isn't secret.
/// - Use at least 600,000 rounds, OWASP's advice for PBKDF2-HMAC-SHA-256 in
///   2023. That can take a second on a phone, so derive the key once, off the UI thread, not on every use.
///
/// To encrypt with it, pass it to
/// [`aead::Key::from_bytes`](crate::aead::Key::from_bytes).
///
/// Never read `rounds` from storage an attacker could change: a huge count
/// hangs the app, and 0 panics. Keep it as a constant in your code (and
/// store a version next to the salt if you might raise it later).
///
/// # Panics
///
/// If `rounds` is 0.
pub fn pbkdf2_sha256(
    password: impl AsRef<[u8]>,
    salt: impl AsRef<[u8]>,
    rounds: u32,
) -> Zeroizing<[u8; 32]> {
    assert!(rounds > 0, "PBKDF2 needs at least one round");
    let mut key = Zeroizing::new([0; 32]);
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password.as_ref(), salt.as_ref(), rounds, key.as_mut());
    key
}
