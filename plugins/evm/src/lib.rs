//! EVM chains for Nilk apps (#54, #55): an RPC client, native and ERC-20
//! balances, amounts, and EIP-1559 transactions sent through the
//! [`nilk_web3::Wallet`]; plain-terms summaries of transactions and dry
//! runs before signing (#69, #72).
//!
//! ```ignore
//! use nilk_web3::ChainId;
//!
//! // Once, at start: where each chain's node is, and use_balance support.
//! nilk_evm::set_rpc_url(ChainId::ETHEREUM, "https://eth.example.com");
//! nilk_evm::register();
//!
//! // In a component:
//! let wallet = use_wallet();
//! let send = use_send_transaction();
//! Button(label: "Send 0.01 ETH", on_pressed: move |_| {
//!     let Some(from) = wallet.account() else { return };
//!     let tx = TxRequest::transfer(to, parse_units("0.01", 18).unwrap());
//!     // Checked for a press now; filled in (nonce, gas, fees) next; then
//!     // the wallet asks the user.
//!     send.send_with(nilk_evm::prepare_transaction(from, tx));
//! })
//! ```
//!
//! # Chain checks
//!
//! A transaction is only prepared when the node at the chain's URL says
//! it is that chain (`eth_chainId`), and carries the chain id, so a wallet
//! can't be asked to sign for one chain while the app shows another.
//! Typed data whose domain names another chain is refused by
//! `nilk-web3` before it reaches the wallet.

mod balance;
mod client;
pub mod erc20;
mod summary;
mod tx;
mod units;

pub use alloy_primitives::{Address, B256, Bytes, U256};
pub use balance::{EvmBalances, register, register_with_transport};
pub use client::{EvmClient, Fees, Receipt, rpc_url, set_rpc_url};
pub use summary::{revert_reason, simulate, summarize, summarize_with};
pub use tx::{TxRequest, prepare_transaction, prepare_transaction_with, wait_for_receipt};
pub use units::{format_units, parse_units};

use nilk_web3::{AccountId, Web3Error};

/// The address of an `eip155` account.
pub fn address_of(account: &AccountId) -> Result<Address, Web3Error> {
    if account.namespace() != "eip155" {
        return Err(Web3Error::UnsupportedChain(account.chain().clone()));
    }
    account.address().parse().map_err(|_| {
        Web3Error::InvalidRequest(format!("not an EVM address: {}", account.address()))
    })
}
