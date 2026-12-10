//! Solana for Nilk apps (#56, #57): an RPC client, SOL and SPL balances,
//! and SOL and SPL transfers, as legacy or v0 transactions, signed and
//! sent by the [`nilk_web3::Wallet`].
//!
//! ```ignore
//! use nilk_web3::ChainId;
//!
//! nilk_solana::set_rpc_url(ChainId::SOLANA, "https://api.mainnet-beta.solana.com");
//! nilk_solana::register();
//!
//! // In a component:
//! let send = use_send_transaction();
//! Button(label: "Send 0.01 SOL", on_pressed: move |_| {
//!     let Some(from) = wallet.account() else { return };
//!     let client = SolanaClient::for_chain(from.chain()).unwrap();
//!     // Checked for a press now; built with a recent blockhash next;
//!     // then the wallet asks the user, signs and sends it.
//!     send.send_with(nilk_solana::prepare_sol_transfer(client, from, to, 10_000_000));
//! })
//! ```
//!
//! The transaction goes to the wallet unsigned; the wallet signs it as
//! the fee payer and sends it. [`SolanaClient::confirm`] waits for it.
//!
//! [`summarize`] decodes a transaction for the confirmation sheet and
//! [`simulate`] dry-runs it on the node (#70, #72).
//!
//! Before building, the node is checked against the account's cluster
//! (its genesis hash), so a devnet account can't sign a mainnet
//! transaction or the reverse.

mod balance;
mod client;
pub mod instructions;
pub mod message;
mod pubkey;
mod send;
mod summary;

pub use balance::{SolanaBalances, register, register_with_transport};
pub use client::{AccountInfo, RecentBlockhash, SolanaClient, rpc_url, set_rpc_url};
pub use message::{
    AccountMeta, Hash, Instruction, LookupTable, Message, MessageAccount, Transaction,
};
pub use pubkey::{Pubkey, associated_token_address, programs};
pub use send::{prepare_sol_transfer, prepare_spl_transfer, prepare_transaction};
pub use summary::{parse_simulation, simulate, summarize, summarize_with};

use nilk_web3::{AccountId, Web3Error};

/// Lamports in one SOL.
pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

/// The public key of a `solana` account.
pub fn pubkey_of(account: &AccountId) -> Result<Pubkey, Web3Error> {
    if account.namespace() != "solana" {
        return Err(Web3Error::UnsupportedChain(account.chain().clone()));
    }
    account.address().parse()
}
