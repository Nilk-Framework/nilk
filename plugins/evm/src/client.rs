//! [`EvmClient`]: JSON-RPC to one chain's node.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use alloy_primitives::{Address, B256, Bytes, U256};
use alloy_sol_types::SolCall;
use nilk_web3::rpc::{HttpRequest, JsonRpc, Transport, default_transport};
use nilk_web3::{ChainId, Web3Error};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::erc20;

fn urls() -> &'static RwLock<HashMap<ChainId, String>> {
    static URLS: OnceLock<RwLock<HashMap<ChainId, String>>> = OnceLock::new();
    URLS.get_or_init(Default::default)
}

/// Sets the node URL for `chain`, for [`EvmClient::for_chain`] and the
/// balance source.
pub fn set_rpc_url(chain: ChainId, url: impl Into<String>) {
    urls()
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(chain, url.into());
}

/// The node URL set for `chain`.
pub fn rpc_url(chain: &ChainId) -> Option<String> {
    urls()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(chain)
        .cloned()
}

/// EIP-1559 fees, in wei per gas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fees {
    pub max_fee_per_gas: U256,
    pub max_priority_fee_per_gas: U256,
}

/// What a mined transaction did.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub transaction_hash: B256,
    pub block_number: U256,
    pub gas_used: U256,
    /// 1 for success, 0 for a revert.
    pub status: U256,
}

impl Receipt {
    pub fn succeeded(&self) -> bool {
        self.status == U256::from(1u8)
    }
}

/// A JSON-RPC client for one EVM chain.
#[derive(Debug, Clone)]
pub struct EvmClient {
    chain: ChainId,
    rpc: JsonRpc,
}

/// What a priority fee falls back to when the node doesn't suggest one:
/// 1.5 gwei.
const DEFAULT_PRIORITY_FEE: u64 = 1_500_000_000;

impl EvmClient {
    /// A client for `chain` (an `eip155` chain) at `url`.
    pub fn new(chain: ChainId, url: impl Into<String>) -> Result<EvmClient, Web3Error> {
        EvmClient::with_transport(chain, url, default_transport())
    }

    pub fn with_transport(
        chain: ChainId,
        url: impl Into<String>,
        transport: Arc<dyn Transport>,
    ) -> Result<EvmClient, Web3Error> {
        if chain.evm_chain_id().is_none() {
            return Err(Web3Error::UnsupportedChain(chain));
        }
        Ok(EvmClient {
            chain,
            rpc: JsonRpc::with_transport(url, transport),
        })
    }

    /// A client for `chain` at the URL set with [`set_rpc_url`].
    pub fn for_chain(chain: &ChainId) -> Result<EvmClient, Web3Error> {
        EvmClient::for_chain_with(chain, default_transport())
    }

    pub(crate) fn for_chain_with(
        chain: &ChainId,
        transport: Arc<dyn Transport>,
    ) -> Result<EvmClient, Web3Error> {
        let url = rpc_url(chain).ok_or_else(|| {
            Web3Error::InvalidRequest(format!(
                "no RPC URL for {chain}: call nilk_evm::set_rpc_url"
            ))
        })?;
        EvmClient::with_transport(chain.clone(), url, transport)
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    /// The chain id the node reports.
    pub async fn chain_id(&self) -> Result<u64, Web3Error> {
        let id: U256 = self.rpc.call("eth_chainId", ()).await?;
        u64::try_from(id).map_err(|_| Web3Error::Network("chain id out of range".into()))
    }

    /// Fails unless the node is the chain this client is for.
    pub async fn check_chain(&self) -> Result<(), Web3Error> {
        let expected = self.chain.evm_chain_id().expect("an eip155 chain");
        let actual = self.chain_id().await?;
        if actual != expected {
            return Err(Web3Error::InvalidRequest(format!(
                "the node for {} is chain {actual}, not {expected}",
                self.chain
            )));
        }
        Ok(())
    }

    pub async fn block_number(&self) -> Result<u64, Web3Error> {
        let n: U256 = self.rpc.call("eth_blockNumber", ()).await?;
        u64::try_from(n).map_err(|_| Web3Error::Network("block number out of range".into()))
    }

    /// The native balance of `address`, in wei.
    pub async fn balance(&self, address: Address) -> Result<U256, Web3Error> {
        self.rpc.call("eth_getBalance", (address, "latest")).await
    }

    /// `eth_call` to `to` with `data`, at the latest block.
    pub async fn call(&self, to: Address, data: Bytes) -> Result<Bytes, Web3Error> {
        self.rpc
            .call("eth_call", (json!({ "to": to, "data": data }), "latest"))
            .await
    }

    /// The ERC-20 balance of `owner` in `token`, in base units.
    pub async fn erc20_balance(&self, token: Address, owner: Address) -> Result<U256, Web3Error> {
        let out = self.call(token, erc20::balance_of_data(owner)).await?;
        erc20::balanceOfCall::abi_decode_returns(&out).map_err(decode_error)
    }

    pub async fn erc20_decimals(&self, token: Address) -> Result<u8, Web3Error> {
        let out = self.call(token, erc20::decimals_data()).await?;
        erc20::decimalsCall::abi_decode_returns(&out).map_err(decode_error)
    }

    pub async fn erc20_symbol(&self, token: Address) -> Result<String, Web3Error> {
        let out = self.call(token, erc20::symbol_data()).await?;
        erc20::symbolCall::abi_decode_returns(&out).map_err(decode_error)
    }

    /// The next nonce of `address`, counting pending transactions.
    pub async fn nonce(&self, address: Address) -> Result<u64, Web3Error> {
        let n: U256 = self
            .rpc
            .call("eth_getTransactionCount", (address, "pending"))
            .await?;
        u64::try_from(n).map_err(|_| Web3Error::Network("nonce out of range".into()))
    }

    /// The gas `tx` (an `eth_estimateGas` object) needs.
    pub async fn estimate_gas(&self, tx: &Value) -> Result<u64, Web3Error> {
        let gas: U256 = self.rpc.call("eth_estimateGas", (tx,)).await?;
        u64::try_from(gas).map_err(|_| Web3Error::Network("gas out of range".into()))
    }

    /// Fees for the next block: the node's suggested priority fee (or 1.5
    /// gwei), and a maximum of twice the latest base fee plus that, which
    /// stays valid through several full blocks.
    pub async fn fees(&self) -> Result<Fees, Web3Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Block {
            base_fee_per_gas: Option<U256>,
        }
        let block: Block = self
            .rpc
            .call("eth_getBlockByNumber", ("latest", false))
            .await?;
        let base = block.base_fee_per_gas.ok_or_else(|| {
            Web3Error::UnsupportedChain(self.chain.clone()) // no EIP-1559
        })?;
        let priority: U256 = match self.rpc.call("eth_maxPriorityFeePerGas", ()).await {
            Ok(fee) => fee,
            Err(Web3Error::Rpc { .. }) => U256::from(DEFAULT_PRIORITY_FEE),
            Err(e) => return Err(e),
        };
        Ok(Fees {
            max_fee_per_gas: base * U256::from(2u8) + priority,
            max_priority_fee_per_gas: priority,
        })
    }

    /// The receipt of transaction `hash`, once it is mined.
    pub async fn receipt(&self, hash: B256) -> Result<Option<Receipt>, Web3Error> {
        self.rpc.call("eth_getTransactionReceipt", (hash,)).await
    }
}

/// A node's JSON-RPC error object, with the `data` that
/// [`Web3Error::Rpc`] leaves out (an `eth_call` revert's output).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NodeError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl EvmClient {
    /// Calls `method` with `params` and keeps the node's error object
    /// whole: the outer error is for transport failures only.
    pub(crate) async fn call_raw(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Result<Value, NodeError>, Web3Error> {
        let body = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        }))
        .map_err(|e| Web3Error::InvalidRequest(e.to_string()))?;
        let response = self
            .rpc
            .transport()
            .send(HttpRequest::post(self.rpc.url(), "application/json", body))
            .await?;
        let reply: Value = response.json().map_err(|e| {
            if response.status >= 400 {
                Web3Error::Network(format!("{method}: HTTP {}", response.status))
            } else {
                e
            }
        })?;
        if let Some(error) = reply.get("error") {
            return Ok(Err(NodeError {
                code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                message: error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
                    .to_owned(),
                data: error.get("data").cloned(),
            }));
        }
        Ok(Ok(reply.get("result").cloned().unwrap_or(Value::Null)))
    }
}

fn decode_error(e: alloy_sol_types::Error) -> Web3Error {
    Web3Error::Network(format!("unexpected contract answer: {e}"))
}
