//! [`Secret`]: a value that never shows up in logs, errors or panics.

use std::fmt;

use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// A secret: a private key, a seed phrase, a session key.
///
/// - `Debug` and `Display` print `Secret([redacted])`, so it can sit in a
///   struct that derives `Debug`, or in an error, without leaking.
/// - It has no `Serialize`: it can't be sent to a plugin, saved or logged
///   as JSON by accident. Encode it explicitly where it must leave.
/// - Its memory is overwritten with zeros when it is dropped.
/// - `==` takes the same time wherever the values differ (for byte and
///   string secrets).
///
/// Read it with [`expose_secret`](Self::expose_secret), as late and as
/// briefly as possible.
///
/// ```
/// use nilk_web3::Secret;
/// let key = Secret::new(String::from("my seed phrase"));
/// assert_eq!(format!("{key:?}"), "Secret([redacted])");
/// assert_eq!(key.expose_secret(), "my seed phrase");
/// ```
///
/// What it does not protect against: copies the program made before
/// wrapping the value or after exposing it (a `String` that grew moved its
/// old bytes without zeroing them), the value being swapped to disk, and
/// anyone who can read the process's memory. See the Web3 threat model.
pub struct Secret<T: Zeroize>(T);

impl<T: Zeroize> Secret<T> {
    pub fn new(value: T) -> Secret<T> {
        Secret(value)
    }

    /// The value. Don't keep, log or copy it.
    pub fn expose_secret(&self) -> &T {
        &self.0
    }
}

impl<T: Zeroize> Drop for Secret<T> {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl<T: Zeroize> ZeroizeOnDrop for Secret<T> {}

impl<T: Zeroize> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

impl<T: Zeroize> fmt::Display for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret([redacted])")
    }
}

impl<T: Zeroize + Clone> Clone for Secret<T> {
    fn clone(&self) -> Self {
        Secret(self.0.clone())
    }
}

impl<T: Zeroize> From<T> for Secret<T> {
    fn from(value: T) -> Self {
        Secret(value)
    }
}

impl PartialEq for Secret<Vec<u8>> {
    fn eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }
}

impl Eq for Secret<Vec<u8>> {}

impl PartialEq for Secret<String> {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_bytes().ct_eq(other.0.as_bytes()).into()
    }
}

impl Eq for Secret<String> {}

impl<const N: usize> PartialEq for Secret<[u8; N]> {
    fn eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }
}

impl<const N: usize> Eq for Secret<[u8; N]> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    #[allow(dead_code)]
    struct Wallet {
        name: &'static str,
        key: Secret<Vec<u8>>,
    }

    #[test]
    fn never_prints_the_value() {
        let w = Wallet {
            name: "main",
            key: Secret::new(b"hunter2".to_vec()),
        };
        let debug = format!("{w:?}");
        assert!(debug.contains("Secret([redacted])"), "{debug}");
        assert!(!debug.contains("104"), "{debug}"); // b'h'
        assert_eq!(format!("{}", w.key), "Secret([redacted])");
        assert_eq!(format!("{:#?}", w.key), "Secret([redacted])");

        let phrase = Secret::new(String::from("correct horse battery staple"));
        let panic = std::panic::catch_unwind(|| panic!("failed with {phrase:?}")).unwrap_err();
        let message = panic.downcast_ref::<String>().unwrap();
        assert!(!message.contains("horse"), "{message}");
    }

    #[test]
    fn compares_by_value() {
        assert_eq!(Secret::new(vec![1u8, 2]), Secret::new(vec![1u8, 2]));
        assert_ne!(Secret::new(vec![1u8, 2]), Secret::new(vec![1u8, 3]));
        assert_ne!(Secret::new(vec![1u8]), Secret::new(vec![1u8, 2]));
        assert_eq!(Secret::new([7u8; 4]), Secret::new([7u8; 4]));
        assert_eq!(
            Secret::new(String::from("a")),
            Secret::new(String::from("a"))
        );
    }

    #[test]
    fn zeroizes_its_value() {
        // Drop runs `zeroize`; check it empties the value.
        let mut s = Secret::new(vec![1u8, 2, 3]);
        s.0.zeroize();
        assert!(s.expose_secret().is_empty());
    }
}
