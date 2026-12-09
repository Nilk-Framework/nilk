//! Amounts: base units (wei) to decimal text and back.

use alloy_primitives::U256;
use nilk_web3::Web3Error;

/// `amount` base units as a decimal number with `decimals` places,
/// without trailing zeros: `format_units(1_500_000_000_000_000_000, 18)`
/// is `"1.5"`.
///
/// ```
/// use nilk_evm::{U256, format_units};
/// assert_eq!(format_units(U256::from(1_500_000_000_000_000_000u128), 18), "1.5");
/// assert_eq!(format_units(U256::from(1u8), 6), "0.000001");
/// assert_eq!(format_units(U256::ZERO, 18), "0");
/// ```
pub fn format_units(amount: U256, decimals: u8) -> String {
    let digits = amount.to_string();
    let decimals = decimals as usize;
    if decimals == 0 {
        return digits;
    }
    let padded = format!("{digits:0>width$}", width = decimals + 1);
    let (whole, fraction) = padded.split_at(padded.len() - decimals);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    }
}

/// Decimal text as base units with `decimals` places: `"1.5"` with 18 is
/// 1.5 × 10¹⁸. More places than `decimals` is an error, not rounded.
///
/// ```
/// use nilk_evm::{U256, parse_units};
/// assert_eq!(parse_units("1.5", 18).unwrap(), U256::from(1_500_000_000_000_000_000u128));
/// assert_eq!(parse_units("0.000001", 6).unwrap(), U256::from(1u8));
/// assert!(parse_units("0.0000001", 6).is_err());
/// assert!(parse_units("-1", 6).is_err());
/// ```
pub fn parse_units(text: &str, decimals: u8) -> Result<U256, Web3Error> {
    let bad = || Web3Error::InvalidRequest(format!("not an amount: {text:?}"));
    let text = text.trim();
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(bad());
    }
    let decimals = decimals as usize;
    if fraction.len() > decimals {
        return Err(Web3Error::InvalidRequest(format!(
            "{text} has more than {decimals} decimal places"
        )));
    }
    let digits = format!("{whole}{fraction:0<decimals$}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Ok(U256::ZERO);
    }
    U256::from_str_radix(digits, 10).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for (text, decimals) in [("1", 18), ("0.1", 18), ("123.456", 6), ("42", 0), ("0", 9)] {
            let units = parse_units(text, decimals).unwrap();
            assert_eq!(format_units(units, decimals), text);
        }
    }

    #[test]
    fn rejects_bad_text() {
        for text in ["", ".", "1.2.3", "abc", "1e18", " 1 2"] {
            assert!(parse_units(text, 18).is_err(), "{text}");
        }
        assert_eq!(parse_units(".5", 1).unwrap(), U256::from(5u8));
        assert_eq!(parse_units("5.", 1).unwrap(), U256::from(50u8));
    }
}
