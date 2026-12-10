//! [`SolanaClient`]: JSON-RPC to one cluster.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use nilk_web3::rpc::{JsonRpc, Transport, default_transport};
use nilk_web3::{ChainId, Web3Error};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::message::{Hash, LookupTable};
use crate::pubkey::Pubkey;

fn urls() -> &'static RwLock<HashMap<ChainId, String>> {
    static URLS: OnceLock<RwLock<HashMap<ChainId, String>>> = OnceLock::new();
    URLS.get_or_init(Default::default)
}

/// Sets the RPC URL for `chain` (a `solana` chain).
pub fn set_rpc_url(chain: ChainId, url: impl Into<String>) {
    urls()
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(chain, url.into());
}

/// The RPC URL set for `chain`.
pub fn rpc_url(chain: &ChainId) -> Option<String> {
    urls()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(chain)
        .cloned()
}

/// An account's lamports, owner and data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInfo {
    pub lamports: u64,
    pub owner: Pubkey,
    pub data: Vec<u8>,
}

/// A recent blockhash and the last block height it is valid at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecentBlockhash {
    pub blockhash: Hash,
    pub last_valid_block_height: u64,
}

/// A JSON-RPC client for one Solana cluster.
#[derive(Debug, Clone)]
pub struct SolanaClient {
    chain: ChainId,
    rpc: JsonRpc,
}

#[derive(Deserialize)]
struct WithContext<T> {
    value: T,
}

/// The bytes of a mint before its `decimals` field.
const MINT_DECIMALS_OFFSET: usize = 44;
/// The bytes of a lookup table before its addresses.
const LOOKUP_TABLE_META_SIZE: usize = 56;

impl SolanaClient {
    /// A client for `chain` (a `solana` chain) at `url`.
    pub fn new(chain: ChainId, url: impl Into<String>) -> Result<SolanaClient, Web3Error> {
        SolanaClient::with_transport(chain, url, default_transport())
    }

    pub fn with_transport(
        chain: ChainId,
        url: impl Into<String>,
        transport: Arc<dyn Transport>,
    ) -> Result<SolanaClient, Web3Error> {
        if chain.namespace() != "solana" {
            return Err(Web3Error::UnsupportedChain(chain));
        }
        Ok(SolanaClient {
            chain,
            rpc: JsonRpc::with_transport(url, transport),
        })
    }

    /// A client for `chain` at the URL set with [`set_rpc_url`].
    pub fn for_chain(chain: &ChainId) -> Result<SolanaClient, Web3Error> {
        SolanaClient::for_chain_with(chain, default_transport())
    }

    pub(crate) fn for_chain_with(
        chain: &ChainId,
        transport: Arc<dyn Transport>,
    ) -> Result<SolanaClient, Web3Error> {
        let url = rpc_url(chain).ok_or_else(|| {
            Web3Error::InvalidRequest(format!(
                "no RPC URL for {chain}: call nilk_solana::set_rpc_url"
            ))
        })?;
        SolanaClient::with_transport(chain.clone(), url, transport)
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    /// Fails unless the node is the cluster this client is for: a CAIP-2
    /// Solana reference is the start of the genesis hash.
    pub async fn check_chain(&self) -> Result<(), Web3Error> {
        let genesis: String = self.rpc.call("getGenesisHash", ()).await?;
        if !genesis.starts_with(self.chain.reference()) {
            return Err(Web3Error::InvalidRequest(format!(
                "the node for {} has genesis hash {genesis}",
                self.chain
            )));
        }
        Ok(())
    }

    /// The SOL balance of `account`, in lamports.
    pub async fn balance(&self, account: &Pubkey) -> Result<u64, Web3Error> {
        let reply: WithContext<u64> = self
            .rpc
            .call(
                "getBalance",
                (account, json!({ "commitment": "confirmed" })),
            )
            .await?;
        Ok(reply.value)
    }

    /// The account at `key`, or `None` if there is none.
    pub async fn account(&self, key: &Pubkey) -> Result<Option<AccountInfo>, Web3Error> {
        #[derive(Deserialize)]
        struct Raw {
            lamports: u64,
            owner: Pubkey,
            data: (String, String),
        }
        let reply: WithContext<Option<Raw>> = self
            .rpc
            .call(
                "getAccountInfo",
                (
                    key,
                    json!({ "encoding": "base64", "commitment": "confirmed" }),
                ),
            )
            .await?;
        reply
            .value
            .map(|raw| {
                Ok(AccountInfo {
                    lamports: raw.lamports,
                    owner: raw.owner,
                    data: BASE64
                        .decode(raw.data.0)
                        .map_err(|e| Web3Error::Network(format!("bad account data: {e}")))?,
                })
            })
            .transpose()
    }

    /// The token program that owns `mint`, and its decimals.
    pub async fn mint(&self, mint: &Pubkey) -> Result<(Pubkey, u8), Web3Error> {
        let info = self
            .account(mint)
            .await?
            .ok_or_else(|| Web3Error::InvalidRequest(format!("no mint {mint}")))?;
        let decimals = *info
            .data
            .get(MINT_DECIMALS_OFFSET)
            .ok_or_else(|| Web3Error::InvalidRequest(format!("{mint} is not a mint")))?;
        Ok((info.owner, decimals))
    }

    /// The balance of `owner` in `mint`, summed over its token accounts,
    /// in base units, and the mint's decimals.
    pub async fn token_balance(
        &self,
        owner: &Pubkey,
        mint: &Pubkey,
    ) -> Result<(u128, u8), Web3Error> {
        let reply: WithContext<Vec<Value>> = self
            .rpc
            .call(
                "getTokenAccountsByOwner",
                (
                    owner,
                    json!({ "mint": mint }),
                    json!({ "encoding": "jsonParsed", "commitment": "confirmed" }),
                ),
            )
            .await?;
        let mut total: u128 = 0;
        let mut decimals = None;
        for account in &reply.value {
            let amount = &account["account"]["data"]["parsed"]["info"]["tokenAmount"];
            total += amount["amount"]
                .as_str()
                .and_then(|a| a.parse::<u128>().ok())
                .ok_or_else(|| Web3Error::Network("bad token account".into()))?;
            decimals = amount["decimals"].as_u64().map(|d| d as u8);
        }
        let decimals = match decimals {
            Some(d) => d,
            None => self.mint(mint).await?.1,
        };
        Ok((total, decimals))
    }

    pub async fn latest_blockhash(&self) -> Result<RecentBlockhash, Web3Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Raw {
            blockhash: Pubkey,
            last_valid_block_height: u64,
        }
        let reply: WithContext<Raw> = self
            .rpc
            .call(
                "getLatestBlockhash",
                (json!({ "commitment": "confirmed" }),),
            )
            .await?;
        Ok(RecentBlockhash {
            blockhash: Hash(reply.value.blockhash.0),
            last_valid_block_height: reply.value.last_valid_block_height,
        })
    }

    pub async fn block_height(&self) -> Result<u64, Web3Error> {
        self.rpc
            .call("getBlockHeight", (json!({ "commitment": "confirmed" }),))
            .await
    }

    /// The addresses held by lookup table `key`.
    pub async fn lookup_table(&self, key: &Pubkey) -> Result<LookupTable, Web3Error> {
        let info = self
            .account(key)
            .await?
            .ok_or_else(|| Web3Error::InvalidRequest(format!("no lookup table {key}")))?;
        let body = info
            .data
            .get(LOOKUP_TABLE_META_SIZE..)
            .filter(|b| b.len() % 32 == 0)
            .ok_or_else(|| Web3Error::InvalidRequest(format!("{key} is not a lookup table")))?;
        Ok(LookupTable {
            key: *key,
            addresses: body
                .chunks(32)
                .map(|c| Pubkey(c.try_into().expect("32 bytes")))
                .collect(),
        })
    }

    /// Sends a signed transaction; returns its signature.
    pub async fn send_transaction(&self, transaction: &[u8]) -> Result<String, Web3Error> {
        self.rpc
            .call(
                "sendTransaction",
                (BASE64.encode(transaction), json!({ "encoding": "base64" })),
            )
            .await
    }

    /// Runs `transaction` against the node's current state without
    /// sending it (`simulateTransaction`), with signatures unchecked and
    /// the blockhash replaced, at `confirmed` commitment. Returns the
    /// reply's `value`.
    pub async fn simulate_transaction(&self, transaction: &[u8]) -> Result<Value, Web3Error> {
        let reply: WithContext<Value> = self
            .rpc
            .call(
                "simulateTransaction",
                (
                    BASE64.encode(transaction),
                    json!({
                        "encoding": "base64",
                        "sigVerify": false,
                        "replaceRecentBlockhash": true,
                        // The state the balances read, not the older
                        // finalized one (the node's default).
                        "commitment": "confirmed",
                    }),
                ),
            )
            .await?;
        Ok(reply.value)
    }

    /// Waits until transaction `signature` is confirmed, checking every
    /// second, for at most `timeout`. A failed transaction is an error.
    pub async fn confirm(&self, signature: &str, timeout: Duration) -> Result<(), Web3Error> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let reply: WithContext<Vec<Option<Value>>> = self
                .rpc
                .call("getSignatureStatuses", ([signature],))
                .await?;
            if let Some(Some(status)) = reply.value.first() {
                if let Some(err) = status.get("err").filter(|e| !e.is_null()) {
                    return Err(Web3Error::Other(format!("the transaction failed: {err}")));
                }
                if matches!(
                    status.get("confirmationStatus").and_then(Value::as_str),
                    Some("confirmed" | "finalized")
                ) {
                    return Ok(());
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(Web3Error::Timeout);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}
