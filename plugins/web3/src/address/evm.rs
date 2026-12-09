//! EVM addresses: `0x` and 40 hex digits, with the EIP-55 mixed-case
//! checksum.
//!
//! An all-lowercase or all-uppercase address carries no checksum and is
//! accepted as is; a mixed-case one must match EIP-55 exactly, because a
//! wrong case there means a typo.

use tiny_keccak::{Hasher, Keccak};

use super::AddressError;

/// Whether `address` is a well-formed EVM address (see the module docs).
///
/// ```
/// use nilk_web3::address::evm::is_valid_evm_address;
/// assert!(is_valid_evm_address("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"));
/// assert!(is_valid_evm_address("0x5aaeb6053f3e94c9b9a09f33669435e7ef1beaed"));
/// assert!(!is_valid_evm_address("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAeD"));
/// ```
pub fn is_valid_evm_address(address: &str) -> bool {
    check(address).is_ok()
}

/// Checks `address` (see the module docs) and gives the reason it fails.
pub fn check(address: &str) -> Result<(), AddressError> {
    let hex = body(address)?;
    let has_lower = hex.bytes().any(|b| b.is_ascii_lowercase());
    let has_upper = hex.bytes().any(|b| b.is_ascii_uppercase());
    if has_lower && has_upper && checksummed(hex) != hex {
        return Err(AddressError::Checksum);
    }
    Ok(())
}

/// `address` in its EIP-55 checksummed form, whatever its case. A
/// mixed-case address is checked first, so a typo isn't "fixed" into a
/// different valid address.
///
/// ```
/// use nilk_web3::address::evm::to_checksum;
/// assert_eq!(
///     to_checksum("0xfb6916095ca1df60bb79ce92ce3ea74c37c5d359").unwrap(),
///     "0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359",
/// );
/// ```
pub fn to_checksum(address: &str) -> Result<String, AddressError> {
    check(address)?;
    Ok(format!("0x{}", checksummed(body(address)?)))
}

/// The 40 hex digits after `0x`, checked for length and alphabet.
fn body(address: &str) -> Result<&str, AddressError> {
    let hex = address
        .strip_prefix("0x")
        .or_else(|| address.strip_prefix("0X"))
        .ok_or(AddressError::Character)?;
    if hex.len() != 40 {
        return Err(AddressError::Length);
    }
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AddressError::Character);
    }
    Ok(hex)
}

/// EIP-55: a letter is uppercase when the matching nibble of
/// keccak256(lowercase hex) is 8 or more.
fn checksummed(hex: &str) -> String {
    let lower = hex.to_ascii_lowercase();
    let mut hash = [0u8; 32];
    let mut keccak = Keccak::v256();
    keccak.update(lower.as_bytes());
    keccak.finalize(&mut hash);
    lower
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let nibble = (hash[i / 2] >> if i % 2 == 0 { 4 } else { 0 }) & 0x0f;
            if c.is_ascii_alphabetic() && nibble >= 8 {
                c.to_ascii_uppercase()
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test vectors from EIP-55.
    const EIP55: [&str; 8] = [
        "0x52908400098527886E0F7030069857D2E4169EE7",
        "0x8617E340B3D01FA5F11F306F4090FD50E238070D",
        "0xde709f2102306220921060314715629080e2fb77",
        "0x27b1fdb04752bbc536007a920d24acb045561c26",
        "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed",
        "0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359",
        "0xdbF03B407c01E7cD3CBea99509d93f8DDDC8C6FB",
        "0xD1220A0cf47c7B9Be7A2E6BA89F429762e7b9aDb",
    ];

    #[test]
    fn accepts_the_eip55_vectors() {
        for address in EIP55 {
            assert!(is_valid_evm_address(address), "{address}");
        }
    }

    #[test]
    fn checksums_the_mixed_case_vectors() {
        for address in &EIP55[4..] {
            assert_eq!(to_checksum(&address.to_lowercase()).unwrap(), *address);
            assert_eq!(
                to_checksum(&format!("0x{}", address[2..].to_uppercase())).unwrap(),
                *address
            );
        }
    }

    #[test]
    fn rejects_a_wrong_case() {
        let mut bad = EIP55[4].to_owned();
        bad.replace_range(41..42, "D");
        assert_eq!(check(&bad), Err(AddressError::Checksum));
        assert_eq!(to_checksum(&bad), Err(AddressError::Checksum));
    }

    #[test]
    fn rejects_malformed_addresses() {
        assert_eq!(
            check("5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"),
            Err(AddressError::Character)
        );
        assert_eq!(
            check("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeA"),
            Err(AddressError::Length)
        );
        assert_eq!(
            check("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAeg"),
            Err(AddressError::Character)
        );
        assert_eq!(check(""), Err(AddressError::Character));
    }
}
