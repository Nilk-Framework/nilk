//! [`HorizonClient`]: Horizon's REST API for one network.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use nilk_web3::rpc::{HttpRequest, Transport, default_transport};
use nilk_web3::{ChainId, Web3Error};
use serde::Deserialize;
use serde_json::Value;

use crate::passphrase;

fn urls() -> &'static RwLock<HashMap<ChainId, String>> {
    static URLS: OnceLock<RwLock<HashMap<ChainId, String>>> = OnceLock::new();
    URLS.get_or_init(Default::default)
}

/// Sets the Horizon URL for `chain` (`stellar:pubnet` or
/// `stellar:testnet`).
pub fn set_horizon_url(chain: ChainId, url: impl Into<String>) {
    urls()
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(chain, url.into());
}

/// The Horizon URL set for `chain`.
pub fn horizon_url(chain: &ChainId) -> Option<String> {
    urls()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(chain)
        .cloned()
}

/// One balance of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountBalance {
    /// `None` for lumens; else `CODE:ISSUER`.
    pub asset: Option<String>,
    /// In stroops (7 decimals).
    pub amount: i64,
    /// The trustline's limit, for issued assets.
    pub limit: Option<i64>,
}

/// An account as Horizon reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub sequence: i64,
    pub balances: Vec<AccountBalance>,
}

/// What Horizon says about a submitted transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submitted {
    pub hash: String,
    pub ledger: u64,
}

/// A client for one network's Horizon.
#[derive(Clone)]
pub struct HorizonClient {
    chain: ChainId,
    url: String,
    transport: Arc<dyn Transport>,
}

impl std::fmt::Debug for HorizonClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HorizonClient")
            .field("chain", &self.chain)
            .field("url", &nilk::debug::redact_url(&self.url))
            .finish()
    }
}

impl HorizonClient {
    /// A client for `chain` at `url`.
    pub fn new(chain: ChainId, url: impl Into<String>) -> Result<HorizonClient, Web3Error> {
        HorizonClient::with_transport(chain, url, default_transport())
    }

    pub fn with_transport(
        chain: ChainId,
        url: impl Into<String>,
        transport: Arc<dyn Transport>,
    ) -> Result<HorizonClient, Web3Error> {
        passphrase(&chain)?;
        Ok(HorizonClient {
            chain,
            url: url.into().trim_end_matches('/').to_owned(),
            transport,
        })
    }

    /// A client for `chain` at the URL set with [`set_horizon_url`].
    pub fn for_chain(chain: &ChainId) -> Result<HorizonClient, Web3Error> {
        HorizonClient::for_chain_with(chain, default_transport())
    }

    pub(crate) fn for_chain_with(
        chain: &ChainId,
        transport: Arc<dyn Transport>,
    ) -> Result<HorizonClient, Web3Error> {
        let url = horizon_url(chain).ok_or_else(|| {
            Web3Error::InvalidRequest(format!(
                "no Horizon URL for {chain}: call nilk_stellar::set_horizon_url"
            ))
        })?;
        HorizonClient::with_transport(chain.clone(), url, transport)
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    /// This network's passphrase.
    pub fn passphrase(&self) -> &'static str {
        passphrase(&self.chain).expect("checked when made")
    }

    async fn get(&self, path: &str) -> Result<(u16, Value), Web3Error> {
        let response = self
            .transport
            .send(HttpRequest::get(format!("{}{path}", self.url)))
            .await?;
        let body = if response.body.is_empty() {
            Value::Null
        } else {
            response.json()?
        };
        Ok((response.status, body))
    }

    /// Fails unless Horizon is on this client's network.
    pub async fn check_network(&self) -> Result<(), Web3Error> {
        let (_, root) = self.get("/").await?;
        let actual = root["network_passphrase"].as_str().unwrap_or_default();
        if actual != self.passphrase() {
            return Err(Web3Error::InvalidRequest(format!(
                "the Horizon for {} is on the network {actual:?}",
                self.chain
            )));
        }
        Ok(())
    }

    /// Account `id`, or `None` if it doesn't exist (yet).
    pub async fn account(&self, id: &str) -> Result<Option<Account>, Web3Error> {
        #[derive(Deserialize)]
        struct Raw {
            id: String,
            sequence: String,
            balances: Vec<RawBalance>,
        }
        #[derive(Deserialize)]
        struct RawBalance {
            balance: String,
            asset_type: String,
            asset_code: Option<String>,
            asset_issuer: Option<String>,
            limit: Option<String>,
        }
        let (status, body) = self.get(&format!("/accounts/{id}")).await?;
        if status == 404 {
            return Ok(None);
        }
        if status >= 400 {
            return Err(Web3Error::Network(format!("Horizon answered {status}")));
        }
        let raw: Raw = serde_json::from_value(body)
            .map_err(|e| Web3Error::Network(format!("unexpected account: {e}")))?;
        let mut balances = Vec::new();
        for b in raw.balances {
            // Liquidity pool shares have no code.
            let asset = match (b.asset_type.as_str(), b.asset_code, b.asset_issuer) {
                ("native", _, _) => None,
                (_, Some(code), Some(issuer)) => Some(format!("{code}:{issuer}")),
                _ => continue,
            };
            balances.push(AccountBalance {
                asset,
                amount: crate::parse_amount(&b.balance)?,
                limit: b.limit.as_deref().map(crate::parse_amount).transpose()?,
            });
        }
        Ok(Some(Account {
            id: raw.id,
            sequence: raw
                .sequence
                .parse()
                .map_err(|_| Web3Error::Network("bad sequence".into()))?,
            balances,
        }))
    }

    /// The base fee per operation of the last ledger, in stroops (at
    /// least 100).
    pub async fn base_fee(&self) -> Result<u32, Web3Error> {
        let (_, stats) = self.get("/fee_stats").await?;
        Ok(stats["last_ledger_base_fee"]
            .as_str()
            .and_then(|f| f.parse().ok())
            .unwrap_or(100)
            .max(100))
    }

    /// Submits a signed `TransactionEnvelope`. A failed transaction is an
    /// error holding Horizon's result codes.
    pub async fn submit(&self, envelope: &[u8]) -> Result<Submitted, Web3Error> {
        self.check_network().await?;
        let body = format!("tx={}", form_encode(&BASE64.encode(envelope)));
        let response = self
            .transport
            .send(HttpRequest::post(
                format!("{}/transactions", self.url),
                "application/x-www-form-urlencoded",
                body.into_bytes(),
            ))
            .await?;
        let reply: Value = response.json()?;
        if response.status >= 400 {
            let codes = &reply["extras"]["result_codes"];
            return Err(Web3Error::Other(format!(
                "the transaction failed: {}",
                if codes.is_null() {
                    reply["title"].clone()
                } else {
                    codes.clone()
                }
            )));
        }
        Ok(Submitted {
            hash: reply["hash"].as_str().unwrap_or_default().to_owned(),
            ledger: reply["ledger"].as_u64().unwrap_or_default(),
        })
    }
}

/// Percent-encodes base64 for a form body.
fn form_encode(text: &str) -> String {
    text.replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D")
}
