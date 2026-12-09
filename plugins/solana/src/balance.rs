//! `use_balance` for `solana` chains.

use std::sync::Arc;

use nilk_web3::rpc::{Transport, default_transport};
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{AccountId, Asset, Balance, BalanceSource, Web3Error, register_balance_source};

use crate::client::SolanaClient;
use crate::pubkey::Pubkey;
use crate::pubkey_of;

/// Reads SOL and SPL balances from the URLs set with
/// [`set_rpc_url`](crate::set_rpc_url). `Asset::Token` is the mint
/// address.
pub struct SolanaBalances {
    transport: Arc<dyn Transport>,
}

/// Makes `use_balance` read `solana` chains through their RPC URLs.
pub fn register() {
    register_with_transport(default_transport());
}

/// The same, over `transport` (a mock, in tests).
pub fn register_with_transport(transport: Arc<dyn Transport>) {
    register_balance_source("solana", SolanaBalances { transport });
}

impl BalanceSource for SolanaBalances {
    fn balance(
        &self,
        account: AccountId,
        asset: Asset,
    ) -> BoxFuture<'_, Result<Balance, Web3Error>> {
        Box::pin(async move {
            let client = SolanaClient::for_chain_with(account.chain(), self.transport.clone())?;
            let owner = pubkey_of(&account)?;
            match asset {
                Asset::Native => Ok(Balance {
                    amount: client.balance(&owner).await?.to_string(),
                    decimals: 9,
                    symbol: "SOL".into(),
                }),
                Asset::Token(mint) => {
                    let mint: Pubkey = mint.parse()?;
                    let (amount, decimals) = client.token_balance(&owner, &mint).await?;
                    Ok(Balance {
                        amount: amount.to_string(),
                        decimals,
                        // Symbols live in token metadata, which this
                        // doesn't read: the mint, shortened.
                        symbol: nilk_web3::address::shorten(&mint.to_string(), 4),
                    })
                }
            }
        })
    }
}
