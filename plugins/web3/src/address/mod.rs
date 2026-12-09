//! Address checks and display for each chain family: [`evm`] (EIP-55),
//! [`solana`] (base58 public keys) and [`stellar`] (strkeys).

pub mod evm;
pub mod solana;
pub mod stellar;

use std::fmt;

use crate::AccountId;

/// Why an address was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AddressError {
    /// Not the length the chain's addresses have.
    Length,
    /// A character outside the address's alphabet.
    Character,
    /// A mixed-case EVM address whose case doesn't match EIP-55, or a
    /// Stellar key whose CRC doesn't match.
    Checksum,
    /// A Stellar key of a kind that isn't an account (a seed, say).
    Kind,
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AddressError::Length => "address has the wrong length",
            AddressError::Character => "address has a character outside its alphabet",
            AddressError::Checksum => "address checksum doesn't match",
            AddressError::Kind => "key is not an account address",
        })
    }
}

impl std::error::Error for AddressError {}

/// `address` shortened to its first and last `n` characters around an
/// ellipsis, for display: `shorten("0x1234567890abcdef", 4)` is
/// `0x1234…cdef` (a `0x` prefix is kept on top of the `n`). Addresses too
/// short to shorten are returned whole.
///
/// ```
/// use nilk_web3::address::shorten;
/// assert_eq!(shorten("0xab16a96D359eC26a11e2C2b3d8f8B8942d5Bfcdb", 4), "0xab16…fcdb");
/// assert_eq!(shorten("GBZXN7PIRZGNMHGA7MUUUF4GWPY5AYPV6LY4UV2GL6VJGIQRXFDNMADI", 4), "GBZX…MADI");
/// assert_eq!(shorten("abc", 4), "abc");
/// ```
pub fn shorten(address: &str, n: usize) -> String {
    let (prefix, body) = match address.strip_prefix("0x") {
        Some(rest) => ("0x", rest),
        None => ("", address),
    };
    let chars: Vec<char> = body.chars().collect();
    if chars.len() <= 2 * n + 1 {
        return address.to_owned();
    }
    let head: String = chars[..n].iter().collect();
    let tail: String = chars[chars.len() - n..].iter().collect();
    format!("{prefix}{head}…{tail}")
}

/// Whether `account`'s address is valid for its chain: checked by
/// [`evm`], [`solana`] or [`stellar`] by namespace. Other namespaces are
/// only checked against CAIP-10 (when the id was made), so they pass.
pub fn is_valid(account: &AccountId) -> bool {
    match account.namespace() {
        "eip155" => evm::is_valid_evm_address(account.address()),
        "solana" => solana::is_valid_solana_address(account.address()),
        "stellar" => stellar::is_valid_stellar_account(account.address()),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_with_and_without_a_prefix() {
        assert_eq!(
            shorten("0xab16a96D359eC26a11e2C2b3d8f8B8942d5Bfcdb", 4),
            "0xab16…fcdb"
        );
        assert_eq!(
            shorten("7S3P4HxJpyyigGzodYwHtCxZyUQe9JiBMHyRWXArAaKv", 6),
            "7S3P4H…ArAaKv"
        );
        assert_eq!(shorten("0x123456789", 4), "0x123456789");
        assert_eq!(shorten("", 4), "");
    }

    #[test]
    fn checks_accounts_by_namespace() {
        let ok: AccountId = "eip155:1:0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"
            .parse()
            .unwrap();
        assert!(is_valid(&ok));
        let bad: AccountId = "eip155:1:0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAeD"
            .parse()
            .unwrap();
        assert!(!is_valid(&bad));
        let other: AccountId = "cosmos:cosmoshub-3:cosmos1t2uflqwqe0fsj0shcfkrvpukewcw40yjj6hdc0"
            .parse()
            .unwrap();
        assert!(is_valid(&other));
    }
}
