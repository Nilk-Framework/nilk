//! `use_balance` for `eip155` chains.

use std::sync::Arc;

use alloy_primitives::Address;
use nilk_web3::rpc::{Transport, default_transport};
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{AccountId, Asset, Balance, BalanceSource, Web3Error, register_balance_source};

use crate::address_of;
use crate::client::EvmClient;

/// Reads native and ERC-20 balances from the URLs set with
/// [`set_rpc_url`](crate::set_rpc_url). `Asset::Token` is the token
/// contract's address.
pub struct EvmBalances {
    transport: Arc<dyn Transport>,
}

/// Makes `use_balance` read `eip155` chains through their RPC URLs.
pub fn register() {
    register_with_transport(default_transport());
}

/// The same, over `transport` (a mock, in tests).
pub fn register_with_transport(transport: Arc<dyn Transport>) {
    register_balance_source("eip155", EvmBalances { transport });
}

/// The symbol of a chain's own currency.
pub(crate) fn native_symbol(chain_id: u64) -> &'static str {
    match chain_id {
        137 | 80002 => "POL",
        56 | 97 => "BNB",
        43114 | 43113 => "AVAX",
        100 => "xDAI",
        _ => "ETH",
    }
}

impl BalanceSource for EvmBalances {
    fn balance(
        &self,
        account: AccountId,
        asset: Asset,
    ) -> BoxFuture<'_, Result<Balance, Web3Error>> {
        Box::pin(async move {
            let client = EvmClient::for_chain_with(account.chain(), self.transport.clone())?;
            let owner = address_of(&account)?;
            match asset {
                Asset::Native => {
                    let amount = client.balance(owner).await?;
                    let id = account.chain().evm_chain_id().unwrap_or(1);
                    Ok(Balance {
                        amount: amount.to_string(),
                        decimals: 18,
                        symbol: native_symbol(id).into(),
                    })
                }
                Asset::Token(token) => {
                    let token: Address = token.parse().map_err(|_| {
                        Web3Error::InvalidRequest(format!("not a token address: {token}"))
                    })?;
                    let amount = client.erc20_balance(token, owner).await?;
                    let decimals = client.erc20_decimals(token).await?;
                    let symbol = client.erc20_symbol(token).await?;
                    Ok(Balance {
                        amount: amount.to_string(),
                        decimals,
                        symbol,
                    })
                }
            }
        })
    }
}
