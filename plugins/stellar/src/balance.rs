//! `use_balance` for `stellar` chains.

use std::sync::Arc;

use nilk_web3::rpc::{Transport, default_transport};
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{AccountId, Asset, Balance, BalanceSource, Web3Error, register_balance_source};

use crate::horizon::HorizonClient;
use crate::xdr::StellarAsset;

/// Reads balances from the URLs set with
/// [`set_horizon_url`](crate::set_horizon_url). `Asset::Token` is
/// `CODE:ISSUER`. An account that doesn't exist yet holds 0.
pub struct StellarBalances {
    transport: Arc<dyn Transport>,
}

/// Makes `use_balance` read `stellar` chains through Horizon.
pub fn register() {
    register_with_transport(default_transport());
}

/// The same, over `transport` (a mock, in tests).
pub fn register_with_transport(transport: Arc<dyn Transport>) {
    register_balance_source("stellar", StellarBalances { transport });
}

impl BalanceSource for StellarBalances {
    fn balance(
        &self,
        account: AccountId,
        asset: Asset,
    ) -> BoxFuture<'_, Result<Balance, Web3Error>> {
        Box::pin(async move {
            let client = HorizonClient::for_chain_with(account.chain(), self.transport.clone())?;
            let (wanted, symbol) = match &asset {
                Asset::Native => (None, "XLM".to_owned()),
                Asset::Token(token) => match StellarAsset::parse(token)? {
                    StellarAsset::Native => (None, "XLM".to_owned()),
                    StellarAsset::Issued { code, issuer } => {
                        (Some(format!("{code}:{issuer}")), code)
                    }
                },
            };
            let amount = client
                .account(account.address())
                .await?
                .and_then(|a| a.balances.into_iter().find(|b| b.asset == wanted))
                .map_or(0, |b| b.amount);
            Ok(Balance {
                amount: amount.to_string(),
                decimals: 7,
                symbol,
            })
        })
    }
}
