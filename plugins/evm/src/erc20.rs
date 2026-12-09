//! The ERC-20 calls Nilk uses: `balanceOf`, `decimals`, `symbol` and
//! `transfer`.

use alloy_primitives::{Address, Bytes, U256};
use alloy_sol_types::{SolCall, sol};

sol! {
    interface IERC20 {
        function balanceOf(address owner) external view returns (uint256);
        function decimals() external view returns (uint8);
        function symbol() external view returns (string);
        function transfer(address to, uint256 amount) external returns (bool);
    }
}

/// Call data for `transfer(to, amount)`.
pub fn transfer_data(to: Address, amount: U256) -> Bytes {
    IERC20::transferCall { to, amount }.abi_encode().into()
}

pub(crate) fn balance_of_data(owner: Address) -> Bytes {
    IERC20::balanceOfCall { owner }.abi_encode().into()
}

pub(crate) fn decimals_data() -> Bytes {
    IERC20::decimalsCall {}.abi_encode().into()
}

pub(crate) fn symbol_data() -> Bytes {
    IERC20::symbolCall {}.abi_encode().into()
}

pub(crate) use IERC20::{balanceOfCall, decimalsCall, symbolCall};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_match_the_standard() {
        assert_eq!(
            &balance_of_data(Address::ZERO)[..4],
            [0x70, 0xa0, 0x82, 0x31]
        );
        assert_eq!(&decimals_data()[..], [0x31, 0x3c, 0xe5, 0x67]);
        assert_eq!(&symbol_data()[..], [0x95, 0xd8, 0x9b, 0x41]);
        let data = transfer_data(Address::ZERO, U256::from(1u8));
        assert_eq!(&data[..4], [0xa9, 0x05, 0x9c, 0xbb]);
        assert_eq!(data.len(), 4 + 32 + 32);
    }
}
