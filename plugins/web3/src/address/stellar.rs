//! Stellar account addresses (SEP-23 strkeys): base32 (RFC 4648, no
//! padding) of a version byte, the key, and a CRC16-XModem checksum,
//! little-endian.
//!
//! Accounts are `G…` (an Ed25519 public key, 56 characters) and muxed
//! accounts `M…` (the key plus a 64-bit id, 69 characters). Secret seeds
//! (`S…`) and other strkey kinds are rejected with
//! [`AddressError::Kind`], so a seed pasted into an address field is
//! never accepted as one.

use super::AddressError;

const ACCOUNT: u8 = 6 << 3; // 'G'
const MUXED: u8 = 12 << 3; // 'M'

/// Whether `address` is a valid `G…` or `M…` Stellar account address.
///
/// ```
/// use nilk_web3::address::stellar::is_valid_stellar_account;
/// assert!(is_valid_stellar_account("GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ"));
/// assert!(!is_valid_stellar_account("GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGA"));
/// ```
pub fn is_valid_stellar_account(address: &str) -> bool {
    decode(address).is_ok()
}

/// A decoded Stellar account address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StellarAccount {
    /// `G…`: an Ed25519 public key.
    Account([u8; 32]),
    /// `M…`: a public key plus a 64-bit id that tells apart users of one
    /// account.
    Muxed { key: [u8; 32], id: u64 },
}

impl StellarAccount {
    /// The Ed25519 public key, for either kind.
    pub fn key(&self) -> &[u8; 32] {
        match self {
            StellarAccount::Account(key) | StellarAccount::Muxed { key, .. } => key,
        }
    }
}

/// Decodes and checks a `G…` or `M…` address.
pub fn decode(address: &str) -> Result<StellarAccount, AddressError> {
    let raw = decode_base32(address)?;
    let (version, rest) = raw.split_first().ok_or(AddressError::Length)?;
    let expected_len = match *version {
        ACCOUNT => 32,
        MUXED => 40,
        _ => {
            return Err(
                if address.starts_with(['G', 'M', 'S', 'T', 'X', 'P', 'C']) {
                    AddressError::Kind
                } else {
                    AddressError::Character
                },
            );
        }
    };
    if rest.len() != expected_len + 2 {
        return Err(AddressError::Length);
    }
    let (payload, crc) = raw.split_at(raw.len() - 2);
    if crc16_xmodem(payload).to_le_bytes() != crc {
        return Err(AddressError::Checksum);
    }
    // Re-encoding must give back the same text, which rules out
    // non-canonical trailing bits in the last base32 character.
    if encode_base32(&raw) != address {
        return Err(AddressError::Checksum);
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&payload[1..33]);
    Ok(match *version {
        ACCOUNT => StellarAccount::Account(key),
        _ => StellarAccount::Muxed {
            key,
            id: u64::from_be_bytes(payload[33..41].try_into().expect("8 bytes")),
        },
    })
}

/// `account` written as a strkey.
pub fn encode(account: &StellarAccount) -> String {
    let mut raw = Vec::with_capacity(43);
    match account {
        StellarAccount::Account(key) => {
            raw.push(ACCOUNT);
            raw.extend_from_slice(key);
        }
        StellarAccount::Muxed { key, id } => {
            raw.push(MUXED);
            raw.extend_from_slice(key);
            raw.extend_from_slice(&id.to_be_bytes());
        }
    }
    let crc = crc16_xmodem(&raw);
    raw.extend_from_slice(&crc.to_le_bytes());
    encode_base32(&raw)
}

const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn decode_base32(text: &str) -> Result<Vec<u8>, AddressError> {
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for c in text.bytes() {
        let value = BASE32
            .iter()
            .position(|&a| a == c)
            .ok_or(AddressError::Character)? as u32;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

fn encode_base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | byte as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(BASE32[((buffer >> bits) & 31) as usize] as char);
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(BASE32[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// CRC16-XModem: polynomial 0x1021, initial value 0.
fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in bytes {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    // Valid and invalid vectors from SEP-23.
    const G: &str = "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ";
    /// `G` with the ID 2^63.
    const M: &str = "MA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVAAAAAAAAAAAAAJLK";
    /// `G` with the ID 0.
    const M0: &str = "MA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJUAAAAAAAAAAAACJUQ";

    #[test]
    fn crc16_matches_the_xmodem_check_value() {
        assert_eq!(crc16_xmodem(b"123456789"), 0x31C3);
    }

    #[test]
    fn decodes_the_sep23_accounts() {
        let account = decode(G).unwrap();
        assert!(matches!(account, StellarAccount::Account(_)));
        assert_eq!(encode(&account), G);

        let muxed = decode(M).unwrap();
        match &muxed {
            StellarAccount::Muxed { key, id } => {
                assert_eq!(key, account.key());
                assert_eq!(*id, 1 << 63);
            }
            other => panic!("expected muxed, got {other:?}"),
        }
        assert_eq!(encode(&muxed), M);

        let zero = decode(M0).unwrap();
        assert!(matches!(&zero, StellarAccount::Muxed { id: 0, .. }));
        assert_eq!(encode(&zero), M0);
    }

    #[test]
    fn rejects_the_sep23_invalid_vectors() {
        for bad in [
            // Wrong checksum.
            "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGA",
            // Too short, and a padded one.
            "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSG",
            "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ====",
            // Lowercase.
            "ga7qynf7sowq3glr2bgmzehxavirza4kvwltjjfc7mgxua74p7ujvsgz",
            // Non-canonical trailing bits.
            "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSG3",
        ] {
            assert!(!is_valid_stellar_account(bad), "{bad}");
        }
    }

    #[test]
    fn rejects_a_secret_seed() {
        assert_eq!(
            decode("SBU2RRGLXH3E5CQHTD3ODLDF2BWDCYUSSBLLZ5GNW7JXHDIYKXZWHOKR"),
            Err(AddressError::Kind)
        );
    }
}
