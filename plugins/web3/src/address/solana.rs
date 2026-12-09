//! Solana addresses: a 32-byte public key written in base58 (the Bitcoin
//! alphabet). They carry no checksum, so a check can only confirm the
//! alphabet and that the key decodes to exactly 32 bytes.

use super::AddressError;

const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Whether `address` is a base58 string that decodes to 32 bytes.
///
/// ```
/// use nilk_web3::address::solana::is_valid_solana_address;
/// assert!(is_valid_solana_address("11111111111111111111111111111111"));
/// assert!(is_valid_solana_address("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"));
/// assert!(!is_valid_solana_address("0OIl"));
/// ```
pub fn is_valid_solana_address(address: &str) -> bool {
    decode(address).is_ok()
}

/// The 32-byte public key `address` encodes.
pub fn decode(address: &str) -> Result<[u8; 32], AddressError> {
    // A 32-byte key is 32 to 44 base58 characters.
    if !(32..=44).contains(&address.len()) {
        return Err(AddressError::Length);
    }
    let bytes = decode_base58(address)?;
    bytes.try_into().map_err(|_| AddressError::Length)
}

/// `key` written as a Solana address.
pub fn encode(key: &[u8; 32]) -> String {
    encode_base58(key)
}

/// Decodes base58 text (the Bitcoin alphabet Solana uses), any length.
pub fn decode_base58(text: &str) -> Result<Vec<u8>, AddressError> {
    let mut out: Vec<u8> = Vec::with_capacity(text.len());
    for c in text.bytes() {
        let digit = ALPHABET
            .iter()
            .position(|&a| a == c)
            .ok_or(AddressError::Character)? as u32;
        // out = out * 58 + digit, little-endian.
        let mut carry = digit;
        for byte in out.iter_mut() {
            carry += *byte as u32 * 58;
            *byte = carry as u8;
            carry >>= 8;
        }
        while carry > 0 {
            out.push(carry as u8);
            carry >>= 8;
        }
    }
    let zeros = text.bytes().take_while(|&b| b == b'1').count();
    out.extend(std::iter::repeat_n(0, zeros));
    out.reverse();
    Ok(out)
}

/// Encodes `bytes` as base58 (the Bitcoin alphabet Solana uses).
pub fn encode_base58(bytes: &[u8]) -> String {
    let mut digits: Vec<u8> = Vec::with_capacity(bytes.len() * 138 / 100 + 1);
    for &byte in bytes {
        // digits = digits * 256 + byte, little-endian base 58.
        let mut carry = byte as u32;
        for digit in digits.iter_mut() {
            carry += (*digit as u32) << 8;
            *digit = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let zeros = bytes.iter().take_while(|&&b| b == 0).count();
    std::iter::repeat_n(b'1', zeros)
        .chain(digits.iter().rev().map(|&d| ALPHABET[d as usize]))
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_well_known_keys() {
        // The system program is the all-zero key.
        assert_eq!(decode("11111111111111111111111111111111").unwrap(), [0; 32]);
        for address in [
            "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
            "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
            "So11111111111111111111111111111111111111112",
            "7S3P4HxJpyyigGzodYwHtCxZyUQe9JiBMHyRWXArAaKv",
        ] {
            let key = decode(address).unwrap();
            assert_eq!(encode(&key), address);
        }
    }

    #[test]
    fn base58_round_trips_leading_zeros() {
        assert_eq!(encode_base58(&[0, 0, 1]), "112");
        assert_eq!(decode_base58("112").unwrap(), [0, 0, 1]);
        assert_eq!(encode_base58(b"hello world"), "StV1DL6CwTryKyV");
        assert_eq!(decode_base58("StV1DL6CwTryKyV").unwrap(), b"hello world");
    }

    #[test]
    fn rejects_bad_addresses() {
        // 0, O, I and l aren't in the alphabet.
        assert_eq!(
            decode("0okenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"),
            Err(AddressError::Character)
        );
        assert_eq!(decode("Tokenkeg"), Err(AddressError::Length));
        // 44 characters that decode to more than 32 bytes.
        assert_eq!(
            decode("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
            Err(AddressError::Length)
        );
        // An EVM address isn't a Solana one.
        assert!(!is_valid_solana_address(
            "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"
        ));
    }
}
