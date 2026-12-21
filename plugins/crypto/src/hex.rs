//! Lowercase hex, for showing and comparing digests. It isn't constant-time
//! and its buffers aren't wiped: don't pass keys or other secrets through
//! it.
//!
//! ```
//! let digest = nilk_crypto::sha256(b"abc");
//! let text = nilk_crypto::hex::encode(digest);
//! assert_eq!(nilk_crypto::hex::decode(&text)?, digest);
//! # Ok::<(), nilk_crypto::Error>(())
//! ```

use crate::Error;

const DIGITS: &[u8; 16] = b"0123456789abcdef";

/// `bytes` as lowercase hex.
pub fn encode(bytes: impl AsRef<[u8]>) -> String {
    let bytes = bytes.as_ref();
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        text.push(DIGITS[usize::from(b >> 4)] as char);
        text.push(DIGITS[usize::from(b & 0xf)] as char);
    }
    text
}

/// The bytes in `text`, upper- or lowercase hex with no separators.
pub fn decode(text: impl AsRef<[u8]>) -> Result<Vec<u8>, Error> {
    let text = text.as_ref();
    if text.len() % 2 != 0 {
        return Err(Error::Hex);
    }
    let (pairs, _) = text.as_chunks::<2>();
    pairs
        .iter()
        .map(|&[hi, lo]| Ok(digit(hi)? << 4 | digit(lo)?))
        .collect()
}

fn digit(c: u8) -> Result<u8, Error> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(Error::Hex),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_byte() {
        let all: Vec<u8> = (0..=255).collect();
        let text = encode(&all);
        assert_eq!(text.len(), 512);
        assert!(text.starts_with("000102") && text.ends_with("fdfeff"));
        assert_eq!(decode(&text).unwrap(), all);
        assert_eq!(decode(text.to_uppercase()).unwrap(), all);
    }

    #[test]
    fn rejects_bad_hex() {
        assert_eq!(decode(""), Ok(vec![]));
        assert_eq!(decode("abc"), Err(Error::Hex));
        assert_eq!(decode("zz"), Err(Error::Hex));
        assert_eq!(decode("0x00"), Err(Error::Hex));
        assert_eq!(decode("00 11"), Err(Error::Hex));
    }
}
