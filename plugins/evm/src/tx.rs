//! EIP-1559 transactions (#55): filled in from the chain, then signed and
//! sent by the wallet.

use std::sync::Arc;
use std::time::Duration;

use alloy_primitives::{Address, B256, Bytes, U256};
use nilk_web3::rpc::{Transport, default_transport};
use nilk_web3::{AccountId, SignRequest, TransactionPayload, Web3Error};
use serde_json::{Value, json};

use crate::client::{EvmClient, Fees, Receipt};
use crate::{address_of, erc20};

/// A transaction to send. Leave `gas`, `fees` and `nonce` out to have
/// [`prepare_transaction`] fill them in.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TxRequest {
    /// `None` deploys a contract.
    pub to: Option<Address>,
    pub value: U256,
    pub data: Bytes,
    pub gas: Option<u64>,
    pub fees: Option<Fees>,
    pub nonce: Option<u64>,
}

impl TxRequest {
    /// Sends `value` wei to `to`.
    pub fn transfer(to: Address, value: U256) -> TxRequest {
        TxRequest {
            to: Some(to),
            value,
            ..TxRequest::default()
        }
    }

    /// Calls contract `to` with `data`.
    pub fn call(to: Address, data: Bytes) -> TxRequest {
        TxRequest {
            to: Some(to),
            data,
            ..TxRequest::default()
        }
    }

    /// Sends `amount` base units of ERC-20 `token` to `to`.
    pub fn erc20_transfer(token: Address, to: Address, amount: U256) -> TxRequest {
        TxRequest::call(token, erc20::transfer_data(to, amount))
    }
}

/// Fills in `tx` from `from`'s chain (through the URL set with
/// [`set_rpc_url`](crate::set_rpc_url)) and makes the request for the
/// wallet: give it to `UseSign::send_with` or `Wallet::sign_after` in a
/// press handler.
///
/// Fails if the node isn't the chain `from` is on.
pub async fn prepare_transaction(from: AccountId, tx: TxRequest) -> Result<SignRequest, Web3Error> {
    prepare_transaction_with(from, tx, default_transport()).await
}

/// The same, over `transport` (a mock, in tests).
pub async fn prepare_transaction_with(
    from: AccountId,
    tx: TxRequest,
    transport: Arc<dyn Transport>,
) -> Result<SignRequest, Web3Error> {
    let client = EvmClient::for_chain_with(from.chain(), transport)?;
    let json = fill(&client, address_of(&from)?, tx).await?;
    Ok(SignRequest::Transaction {
        account: from,
        transaction: TransactionPayload::Json(json),
        send: true,
    })
}

/// The `eth_sendTransaction` object for `tx`, with nonce, gas, fees and
/// the chain id.
async fn fill(client: &EvmClient, from: Address, tx: TxRequest) -> Result<Value, Web3Error> {
    client.check_chain().await?;
    let chain_id = client.chain().evm_chain_id().expect("an eip155 chain");
    let mut object = json!({
        "from": from,
        "value": tx.value,
        "data": tx.data,
        "chainId": U256::from(chain_id),
        "type": "0x2",
    });
    if let Some(to) = tx.to {
        object["to"] = json!(to);
    }
    let nonce = match tx.nonce {
        Some(n) => n,
        None => client.nonce(from).await?,
    };
    object["nonce"] = json!(U256::from(nonce));
    let gas = match tx.gas {
        Some(g) => g,
        // 20% over the estimate: state can change before it is mined.
        None => client.estimate_gas(&object).await?.saturating_mul(6) / 5,
    };
    object["gas"] = json!(U256::from(gas));
    let fees = match tx.fees {
        Some(f) => f,
        None => client.fees().await?,
    };
    object["maxFeePerGas"] = json!(fees.max_fee_per_gas);
    object["maxPriorityFeePerGas"] = json!(fees.max_priority_fee_per_gas);
    Ok(object)
}

/// Waits until transaction `hash` is mined on `chain`, checking every 2
/// seconds, for at most `timeout`.
pub async fn wait_for_receipt(
    client: &EvmClient,
    hash: B256,
    timeout: Duration,
) -> Result<Receipt, Web3Error> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Some(receipt) = client.receipt(hash).await? {
            return Ok(receipt);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(Web3Error::Timeout);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}
