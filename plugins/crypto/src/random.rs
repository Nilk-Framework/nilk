//! Random bytes and UUIDs from the operating system's generator.

use uuid::Uuid;

use crate::Error;

/// Fills `buf` with random bytes from the operating system.
///
/// # Panics
///
/// If the system's generator fails, which doesn't happen in practice on
/// Android or iOS. [`try_fill_random`] returns the error instead.
pub fn fill_random(buf: &mut [u8]) {
    try_fill_random(buf).expect("the system random number generator failed");
}

/// Fills `buf` with random bytes from the operating system, or fails if
/// its generator does.
pub fn try_fill_random(buf: &mut [u8]) -> Result<(), Error> {
    getrandom::fill(buf).map_err(|e| Error::Random(e.to_string()))
}

/// `len` random bytes from the operating system, for keys, salts, tokens
/// and nonces.
///
/// # Panics
///
/// If the system's generator fails (see [`fill_random`]).
/// [`try_random_bytes`] returns the error instead.
pub fn random_bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    fill_random(&mut bytes);
    bytes
}

/// `len` random bytes from the operating system, or the generator's error.
pub fn try_random_bytes(len: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = vec![0; len];
    try_fill_random(&mut bytes)?;
    Ok(bytes)
}

/// A random (version 4) UUID, from 122 bits of the system's generator.
///
/// # Panics
///
/// If the system's generator fails (see [`fill_random`]).
pub fn uuid_v4() -> Uuid {
    let mut bytes = [0; 16];
    fill_random(&mut bytes);
    uuid::Builder::from_random_bytes(bytes).into_uuid()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_bytes_have_the_length_asked_for_and_differ() {
        assert!(random_bytes(0).is_empty());
        let a = random_bytes(32);
        let b = random_bytes(32);
        assert_eq!(a.len(), 32);
        // 2^-256 chance of a false failure.
        assert_ne!(a, b);
        assert_ne!(a, [0; 32]);
    }

    #[test]
    fn uuids_are_version_4_rfc_variant_and_distinct() {
        let a = uuid_v4();
        let b = uuid_v4();
        assert_ne!(a, b);
        assert_eq!(a.get_version(), Some(uuid::Version::Random));
        assert_eq!(a.get_variant(), uuid::Variant::RFC4122);
        let text = a.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(&text[14..15], "4");
    }
}
