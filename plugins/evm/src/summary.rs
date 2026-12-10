//! What an EVM transaction does, in plain terms (#69), and a dry run of it
//! against the chain's latest block (#72).
//!
//! [`summarize`] decodes an `eth_sendTransaction` object into a
//! [`TxSummary`]: native transfers, ERC-20 `transfer`, `approve` and
//! `transferFrom`, ERC-721/1155 `setApprovalForAll` and item transfers.
//! Anything else is a [`TxAction::Call`] with its selector. [`simulate`]
//! runs it with `eth_call` and `eth_estimateGas` and says why it would
//! fail.
//!
//! # Ambiguous selectors
//!
//! ERC-20 and ERC-721 share `approve(address,uint256)` and
//! `transferFrom(address,address,uint256)`; calldata alone can't tell
//! them apart. Both are read as ERC-20 calls: the shown amount is then an
//! ERC-721 item id. Apps that know the contract can say so through
//! [`summarize_with`].

use alloy_primitives::{Address, Bytes, U256};
use alloy_sol_types::{Panic, Revert, SolCall, SolError, sol};
use nilk_web3::{
    Amount, ChainId, Severity, Simulation, TransactionPayload, TxAction, TxSummary, Warning,
    WarningKind, Web3Error,
};
use serde_json::{Map, Value};

use crate::balance::native_symbol;
use crate::client::{EvmClient, NodeError};

sol! {
    interface ISummary {
        function transfer(address to, uint256 amount) external returns (bool);
        function approve(address spender, uint256 amount) external returns (bool);
        function transferFrom(address from, address to, uint256 amount) external returns (bool);
        function setApprovalForAll(address operator, bool approved) external;
        function safeTransferFrom(address from, address to, uint256 tokenId) external;
        function safeTransferFrom(address from, address to, uint256 tokenId, bytes data) external;
        function safeTransferFrom(address from, address to, uint256 id, uint256 amount, bytes data) external;
        function safeBatchTransferFrom(address from, address to, uint256[] ids, uint256[] amounts, bytes data) external;
    }
}

use ISummary::{
    approveCall, safeBatchTransferFromCall, safeTransferFrom_0Call, safeTransferFrom_1Call,
    safeTransferFrom_2Call, setApprovalForAllCall, transferCall, transferFromCall,
};

/// Decodes `payload` (an `eth_sendTransaction` object) on `chain`. Token
/// amounts have no decimals or symbol: see [`summarize_with`].
///
/// Fails with [`Web3Error::InvalidRequest`] for bytes or a malformed
/// object, and [`Web3Error::UnsupportedChain`] for a non-EVM chain.
pub fn summarize(chain: &ChainId, payload: &TransactionPayload) -> Result<TxSummary, Web3Error> {
    summarize_with(chain, payload, &|_| None)
}

/// The same, with `tokens` giving a contract's decimals and symbol (an
/// ERC-721/1155 collection's name goes in the symbol; its decimals are
/// ignored).
pub fn summarize_with(
    chain: &ChainId,
    payload: &TransactionPayload,
    tokens: &dyn Fn(&Address) -> Option<(u8, String)>,
) -> Result<TxSummary, Web3Error> {
    let chain_id = chain
        .evm_chain_id()
        .ok_or_else(|| Web3Error::UnsupportedChain(chain.clone()))?;
    let TransactionPayload::Json(Value::Object(object)) = payload else {
        return Err(invalid("an EVM transaction is a JSON object"));
    };
    let tx = Fields(object);
    let symbol = native_symbol(chain_id);
    let native = |raw: U256| Amount::native(raw, 18, symbol);

    let mut summary = TxSummary::new(chain.clone());
    summary.from = tx.address("from")?.map(|a| a.to_string());
    let to = tx.address("to")?;
    let value = tx.number("value")?.unwrap_or_default();
    let data = match tx.bytes("data")? {
        Some(data) => data,
        None => tx.bytes("input")?.unwrap_or_default(),
    };

    summary.actions = match to {
        None => vec![TxAction::Other {
            description: if value.is_zero() {
                "Deploys a contract".to_owned()
            } else {
                format!("Deploys a contract and sends it {}", native(value))
            },
        }],
        Some(to) if data.is_empty() => vec![TxAction::Transfer {
            from: None,
            to: to.to_string(),
            amount: native(value),
        }],
        Some(to) => match decode_call(to, &data, tokens) {
            Some(mut actions) => {
                if !value.is_zero() {
                    actions.push(TxAction::Transfer {
                        from: None,
                        to: to.to_string(),
                        amount: native(value),
                    });
                }
                actions
            }
            None => vec![TxAction::Call {
                contract: to.to_string(),
                function: (data.len() >= 4).then(|| format!("0x{}", hex(&data[..4]))),
                value: (!value.is_zero()).then(|| native(value)),
            }],
        },
    };

    let price = match tx.number("maxFeePerGas")? {
        Some(p) => Some(p),
        None => tx.number("gasPrice")?,
    };
    if let (Some(gas), Some(price)) = (tx.number("gas")?, price) {
        summary.fee = Some(native(gas.saturating_mul(price)));
    }

    if let Some(id) = tx.number("chainId")?
        && id != U256::from(chain_id)
    {
        summary.warn(Warning::new(
            WarningKind::ChainMismatch,
            Severity::Danger,
            format!("This transaction is for chain {id}, not {chain}."),
        ));
    }
    Ok(summary)
}

/// The actions of a call to `contract` with `data`, if its selector is
/// one this module decodes and the arguments fit it.
fn decode_call(
    contract: Address,
    data: &[u8],
    tokens: &dyn Fn(&Address) -> Option<(u8, String)>,
) -> Option<Vec<TxAction>> {
    let selector: [u8; 4] = data.get(..4)?.try_into().ok()?;
    let token = |raw: U256| {
        let (decimals, symbol) = tokens(&contract).unwrap_or_default();
        Amount::token(raw, decimals, symbol, contract.to_string())
    };
    let item = |id: U256, count: U256| {
        let name = tokens(&contract).map(|(_, s)| s).unwrap_or_default();
        let symbol = if name.is_empty() {
            format!("#{id}")
        } else {
            format!("{name} #{id}")
        };
        Amount::token(count, 0, symbol, contract.to_string())
    };
    let actions = match selector {
        transferCall::SELECTOR => {
            let c = transferCall::abi_decode(data).ok()?;
            vec![TxAction::Transfer {
                from: None,
                to: c.to.to_string(),
                amount: token(c.amount),
            }]
        }
        approveCall::SELECTOR => {
            let c = approveCall::abi_decode(data).ok()?;
            vec![TxAction::Approve {
                token: contract.to_string(),
                spender: c.spender.to_string(),
                // Anything from 2^255 up is "unlimited" in practice.
                amount: (!c.amount.bit(255)).then(|| token(c.amount)),
            }]
        }
        transferFromCall::SELECTOR => {
            let c = transferFromCall::abi_decode(data).ok()?;
            vec![TxAction::Transfer {
                from: Some(c.from.to_string()),
                to: c.to.to_string(),
                amount: token(c.amount),
            }]
        }
        setApprovalForAllCall::SELECTOR => {
            let c = setApprovalForAllCall::abi_decode(data).ok()?;
            vec![TxAction::ApproveAll {
                collection: contract.to_string(),
                operator: c.operator.to_string(),
                approved: c.approved,
            }]
        }
        safeTransferFrom_0Call::SELECTOR => {
            let c = safeTransferFrom_0Call::abi_decode(data).ok()?;
            vec![TxAction::Transfer {
                from: Some(c.from.to_string()),
                to: c.to.to_string(),
                amount: item(c.tokenId, U256::from(1u8)),
            }]
        }
        safeTransferFrom_1Call::SELECTOR => {
            let c = safeTransferFrom_1Call::abi_decode(data).ok()?;
            vec![TxAction::Transfer {
                from: Some(c.from.to_string()),
                to: c.to.to_string(),
                amount: item(c.tokenId, U256::from(1u8)),
            }]
        }
        safeTransferFrom_2Call::SELECTOR => {
            let c = safeTransferFrom_2Call::abi_decode(data).ok()?;
            vec![TxAction::Transfer {
                from: Some(c.from.to_string()),
                to: c.to.to_string(),
                amount: item(c.id, c.amount),
            }]
        }
        safeBatchTransferFromCall::SELECTOR => {
            let c = safeBatchTransferFromCall::abi_decode(data).ok()?;
            if c.ids.len() != c.amounts.len() {
                return None;
            }
            c.ids
                .iter()
                .zip(&c.amounts)
                .map(|(id, count)| TxAction::Transfer {
                    from: Some(c.from.to_string()),
                    to: c.to.to_string(),
                    amount: item(*id, *count),
                })
                .collect()
        }
        _ => return None,
    };
    Some(actions)
}

/// Runs `payload` against the latest block of `client`'s chain: an
/// `eth_call`, then an `eth_estimateGas` for the gas it would use.
///
/// A node that answers with an error (a revert, too little balance for
/// the fees) gives a failed [`Simulation`], with the revert reason when
/// the contract gave one. `Err` is for a payload that isn't an EVM
/// transaction object and for a node that couldn't be reached.
pub async fn simulate(
    client: &EvmClient,
    payload: &TransactionPayload,
) -> Result<Simulation, Web3Error> {
    let TransactionPayload::Json(object @ Value::Object(_)) = payload else {
        return Err(invalid("an EVM transaction is a JSON object"));
    };
    let mut call = object.clone();
    if let Some(fields) = call.as_object_mut()
        && !fields.contains_key("data")
        && let Some(input) = fields.get("input").cloned()
    {
        fields.insert("data".into(), input);
    }
    if let Err(e) = client
        .call_raw("eth_call", serde_json::json!([call, "latest"]))
        .await?
    {
        return Ok(Simulation::failure(failure_message(&e)));
    }
    // The estimate is of what it needs, not capped by the gas it was given.
    let mut estimate = call;
    if let Some(fields) = estimate.as_object_mut() {
        fields.remove("gas");
    }
    match client
        .call_raw("eth_estimateGas", serde_json::json!([estimate]))
        .await?
    {
        Err(e) => Ok(Simulation::failure(failure_message(&e))),
        Ok(gas) => {
            let units = gas
                .as_str()
                .and_then(|s| s.parse::<U256>().ok())
                .and_then(|g| u64::try_from(g).ok());
            Ok(Simulation::success(units))
        }
    }
}

/// A revert's output in words: the `Error(string)` reason, a `Panic`'s
/// meaning, or the selector of a custom error. `None` for empty output.
pub fn revert_reason(data: &[u8]) -> Option<String> {
    if data.is_empty() {
        return None;
    }
    if let Ok(revert) = Revert::abi_decode(data) {
        return Some(revert.reason);
    }
    if let Ok(panic) = Panic::abi_decode(data) {
        return Some(format!("panic: {}", panic.as_geth_str()));
    }
    Some(match data.get(..4) {
        Some(selector) => format!("custom error 0x{}", hex(selector)),
        None => format!("0x{}", hex(data)),
    })
}

/// What the user reads for a node's error: the decoded revert reason,
/// else the node's message.
fn failure_message(error: &NodeError) -> String {
    // Nodes put the output in `data` as hex, some nested one level more.
    let data = match &error.data {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Object(o)) => o.get("data").and_then(Value::as_str),
        _ => None,
    };
    let reason = data
        .and_then(|s| s.parse::<Bytes>().ok())
        .and_then(|b| revert_reason(&b));
    match reason {
        Some(reason) => format!("execution reverted: {reason}"),
        None => error.message.clone(),
    }
}

/// The fields of an `eth_sendTransaction` object.
struct Fields<'a>(&'a Map<String, Value>);

impl Fields<'_> {
    fn get(&self, name: &str) -> Option<&Value> {
        self.0.get(name).filter(|v| !v.is_null())
    }

    fn address(&self, name: &str) -> Result<Option<Address>, Web3Error> {
        self.get(name)
            .map(|v| {
                v.as_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid(format!("`{name}` isn't an address: {v}")))
            })
            .transpose()
    }

    /// A quantity, in hex (`"0x10"`), decimal digits or a JSON number.
    fn number(&self, name: &str) -> Result<Option<U256>, Web3Error> {
        self.get(name)
            .map(|v| {
                let parsed = match v {
                    Value::String(s) => s.parse::<U256>().ok(),
                    Value::Number(n) => n.as_u64().map(U256::from),
                    _ => None,
                };
                parsed.ok_or_else(|| invalid(format!("`{name}` isn't a number: {v}")))
            })
            .transpose()
    }

    fn bytes(&self, name: &str) -> Result<Option<Bytes>, Web3Error> {
        self.get(name)
            .map(|v| {
                v.as_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or_else(|| invalid(format!("`{name}` isn't hex data: {v}")))
            })
            .transpose()
    }
}

fn invalid(message: impl Into<String>) -> Web3Error {
    Web3Error::InvalidRequest(message.into())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use nilk_web3::rpc::{HttpRequest, HttpResponse, Transport};
    use nilk_web3::wallet::BoxFuture;
    use serde_json::json;

    use super::*;

    const FROM: &str = "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed";
    const TO: &str = "0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359";
    /// USDC on Ethereum.
    const USDC: &str = "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48";
    /// Uniswap's Permit2.
    const PERMIT2: &str = "0x000000000022D473030F116dDEE9F6B43aC78BA3";
    /// Bored Ape Yacht Club.
    const BAYC: &str = "0xBC4CA0EdA7647A8aB7C2061c2E118A18a936f13D";
    /// OpenSea's conduit.
    const CONDUIT: &str = "0x1E0049783F008A0085193E00003D00cd54003c71";

    fn addr(s: &str) -> Address {
        s.parse().unwrap()
    }

    fn tx(to: Option<&str>, value: &str, data: &str) -> TransactionPayload {
        let mut object = json!({
            "from": FROM,
            "value": value,
            "data": data,
            "chainId": "0x1",
            "type": "0x2",
            "nonce": "0x7",
            "gas": "0x5208",
            "maxFeePerGas": "0x77359400",
            "maxPriorityFeePerGas": "0x59682f00",
        });
        if let Some(to) = to {
            object["to"] = json!(to);
        }
        TransactionPayload::Json(object)
    }

    fn data(bytes: Vec<u8>) -> String {
        format!("0x{}", hex(&bytes))
    }

    fn one(summary: &TxSummary) -> &TxAction {
        assert_eq!(summary.actions.len(), 1, "{:?}", summary.actions);
        &summary.actions[0]
    }

    #[test]
    fn decodes_a_native_transfer_and_its_fee() {
        // 0.01 ETH, 21000 gas at most 2 gwei.
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(TO), "0x2386f26fc10000", "0x")).unwrap();
        assert_eq!(s.from.as_deref(), Some(FROM));
        assert_eq!(
            one(&s),
            &TxAction::Transfer {
                from: None,
                to: TO.into(),
                amount: Amount::native("10000000000000000", 18, "ETH"),
            }
        );
        assert_eq!(s.fee.as_ref().unwrap().to_string(), "0.000042 ETH");
        assert!(s.warnings.is_empty());
    }

    #[test]
    fn uses_the_chain_s_own_coin() {
        let mut payload = tx(Some(TO), "0xde0b6b3a7640000", "0x");
        if let TransactionPayload::Json(o) = &mut payload {
            o["chainId"] = json!("0x89");
        }
        let s = summarize(&ChainId::evm(137), &payload).unwrap();
        let TxAction::Transfer { amount, .. } = one(&s) else {
            panic!()
        };
        assert_eq!(amount.to_string(), "1 POL");
    }

    #[test]
    fn decodes_an_erc20_transfer_with_known_hex() {
        // transfer(0x28C6c06298d514Db089934071355E5743bf21d60, 1000 USDC)
        let calldata = "0xa9059cbb\
            00000000000000000000000028c6c06298d514db089934071355e5743bf21d60\
            000000000000000000000000000000000000000000000000000000003b9aca00";
        let payload = tx(Some(USDC), "0x0", calldata);
        let s = summarize(&ChainId::ETHEREUM, &payload).unwrap();
        let expected_to = "0x28C6c06298d514Db089934071355E5743bf21d60";
        assert_eq!(
            one(&s),
            &TxAction::Transfer {
                from: None,
                to: expected_to.into(),
                amount: Amount::token("1000000000", 0, "", USDC),
            }
        );

        let usdc = addr(USDC);
        let s = summarize_with(&ChainId::ETHEREUM, &payload, &|a| {
            (*a == usdc).then(|| (6, "USDC".to_owned()))
        })
        .unwrap();
        let TxAction::Transfer { amount, .. } = one(&s) else {
            panic!()
        };
        assert_eq!(amount.to_string(), "1000 USDC");
        assert_eq!(s.actions[0].contract(), Some(USDC));
    }

    #[test]
    fn decodes_an_unlimited_approval() {
        // approve(Permit2, type(uint256).max), as wallets see it every day.
        let calldata = "0x095ea7b3\
            000000000000000000000000000000000022d473030f116ddee9f6b43ac78ba3\
            ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(USDC), "0x0", calldata)).unwrap();
        assert_eq!(
            one(&s),
            &TxAction::Approve {
                token: USDC.into(),
                spender: PERMIT2.into(),
                amount: None,
            }
        );
        let s = s.check(&Default::default());
        assert_eq!(s.warnings[0].kind, WarningKind::UnlimitedApproval);

        // 2^255 counts as unlimited too.
        let huge = U256::from(1u8) << 255;
        let calldata = approveCall {
            spender: addr(PERMIT2),
            amount: huge,
        }
        .abi_encode();
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(USDC), "0x0", &data(calldata))).unwrap();
        assert!(matches!(one(&s), TxAction::Approve { amount: None, .. }));
    }

    #[test]
    fn decodes_a_limited_approval() {
        let calldata = approveCall {
            spender: addr(PERMIT2),
            amount: U256::from(250_000_000u64),
        }
        .abi_encode();
        let s = summarize_with(
            &ChainId::ETHEREUM,
            &tx(Some(USDC), "0x0", &data(calldata)),
            &|_| Some((6, "USDC".into())),
        )
        .unwrap();
        let TxAction::Approve {
            amount: Some(amount),
            ..
        } = one(&s)
        else {
            panic!("{:?}", s.actions)
        };
        assert_eq!(amount.to_string(), "250 USDC");
    }

    #[test]
    fn decodes_transfer_from() {
        let calldata = transferFromCall {
            from: addr(TO),
            to: addr(FROM),
            amount: U256::from(5u8),
        }
        .abi_encode();
        assert_eq!(&calldata[..4], [0x23, 0xb8, 0x72, 0xdd]);
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(USDC), "0x0", &data(calldata))).unwrap();
        assert_eq!(
            one(&s),
            &TxAction::Transfer {
                from: Some(TO.into()),
                to: FROM.into(),
                amount: Amount::token("5", 0, "", USDC),
            }
        );
    }

    #[test]
    fn decodes_set_approval_for_all() {
        // setApprovalForAll(OpenSea conduit, true) on BAYC.
        let calldata = "0xa22cb465\
            0000000000000000000000001e0049783f008a0085193e00003d00cd54003c71\
            0000000000000000000000000000000000000000000000000000000000000001";
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(BAYC), "0x0", calldata)).unwrap();
        assert_eq!(
            one(&s),
            &TxAction::ApproveAll {
                collection: BAYC.into(),
                operator: CONDUIT.into(),
                approved: true,
            }
        );
        assert!(s.check(&Default::default()).is_dangerous());
    }

    #[test]
    fn decodes_nft_transfers() {
        // ERC-721 safeTransferFrom(from, to, 8817).
        let calldata = safeTransferFrom_0Call {
            from: addr(FROM),
            to: addr(TO),
            tokenId: U256::from(8817u64),
        }
        .abi_encode();
        assert_eq!(&calldata[..4], [0x42, 0x84, 0x2e, 0x0e]);
        let s = summarize_with(
            &ChainId::ETHEREUM,
            &tx(Some(BAYC), "0x0", &data(calldata)),
            &|_| Some((0, "BAYC".into())),
        )
        .unwrap();
        assert_eq!(
            one(&s),
            &TxAction::Transfer {
                from: Some(FROM.into()),
                to: TO.into(),
                amount: Amount::token("1", 0, "BAYC #8817", BAYC),
            }
        );

        // The same with data.
        let calldata = safeTransferFrom_1Call {
            from: addr(FROM),
            to: addr(TO),
            tokenId: U256::from(1u8),
            data: Bytes::from_static(b"hi"),
        }
        .abi_encode();
        assert_eq!(&calldata[..4], [0xb8, 0x8d, 0x4f, 0xde]);
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(BAYC), "0x0", &data(calldata))).unwrap();
        assert!(matches!(one(&s), TxAction::Transfer { amount, .. } if amount.symbol == "#1"));

        // ERC-1155: 3 of item 42.
        let calldata = safeTransferFrom_2Call {
            from: addr(FROM),
            to: addr(TO),
            id: U256::from(42u8),
            amount: U256::from(3u8),
            data: Bytes::new(),
        }
        .abi_encode();
        assert_eq!(&calldata[..4], [0xf2, 0x42, 0x43, 0x2a]);
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(BAYC), "0x0", &data(calldata))).unwrap();
        let TxAction::Transfer { amount, .. } = one(&s) else {
            panic!()
        };
        assert_eq!(amount.to_string(), "3 #42");

        // ERC-1155 batch: one transfer per item.
        let calldata = safeBatchTransferFromCall {
            from: addr(FROM),
            to: addr(TO),
            ids: vec![U256::from(1u8), U256::from(2u8)],
            amounts: vec![U256::from(10u8), U256::from(20u8)],
            data: Bytes::new(),
        }
        .abi_encode();
        assert_eq!(&calldata[..4], [0x2e, 0xb2, 0xc2, 0xd6]);
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(BAYC), "0x0", &data(calldata))).unwrap();
        assert_eq!(s.actions.len(), 2);
    }

    #[test]
    fn shows_unknown_calls_by_selector() {
        // WETH deposit() with 1 ETH.
        let weth = "0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2";
        let s = summarize(
            &ChainId::ETHEREUM,
            &tx(Some(weth), "0xde0b6b3a7640000", "0xd0e30db0"),
        )
        .unwrap();
        assert_eq!(
            one(&s),
            &TxAction::Call {
                contract: weth.into(),
                function: Some("0xd0e30db0".into()),
                value: Some(Amount::native("1000000000000000000", 18, "ETH")),
            }
        );

        // A known selector with arguments that don't fit stays unknown.
        let s = summarize(&ChainId::ETHEREUM, &tx(Some(USDC), "0x0", "0xa9059cbb00")).unwrap();
        assert!(matches!(one(&s), TxAction::Call { .. }));
    }

    #[test]
    fn describes_a_contract_creation() {
        let s = summarize(&ChainId::ETHEREUM, &tx(None, "0x0", "0x6080604052")).unwrap();
        assert!(
            matches!(one(&s), TxAction::Other { description } if description == "Deploys a contract")
        );
    }

    #[test]
    fn reads_input_gas_price_and_decimal_numbers() {
        let payload = TransactionPayload::Json(json!({
            "to": USDC,
            "input": data(transferCall { to: addr(TO), amount: U256::from(7u8) }.abi_encode()),
            "gas": 100000,
            "gasPrice": "1000000000",
        }));
        let s = summarize(&ChainId::ETHEREUM, &payload).unwrap();
        assert!(s.from.is_none());
        assert!(matches!(one(&s), TxAction::Transfer { amount, .. } if amount.raw == "7"));
        assert_eq!(s.fee.unwrap().to_string(), "0.0001 ETH");
    }

    #[test]
    fn warns_when_the_payload_names_another_chain() {
        let s = summarize(&ChainId::ETHEREUM_SEPOLIA, &tx(Some(TO), "0x1", "0x")).unwrap();
        assert_eq!(s.warnings[0].kind, WarningKind::ChainMismatch);
    }

    #[test]
    fn refuses_what_isnt_an_evm_transaction() {
        let bytes = TransactionPayload::Bytes(vec![1, 2, 3]);
        assert!(matches!(
            summarize(&ChainId::ETHEREUM, &bytes),
            Err(Web3Error::InvalidRequest(_))
        ));
        for bad in [
            json!("0x1234"),
            json!({ "to": "nope" }),
            json!({ "to": TO, "value": "lots" }),
            json!({ "to": TO, "data": "0xzz" }),
        ] {
            assert!(matches!(
                summarize(&ChainId::ETHEREUM, &TransactionPayload::Json(bad)),
                Err(Web3Error::InvalidRequest(_))
            ));
        }
        assert!(matches!(
            summarize(&ChainId::SOLANA, &tx(Some(TO), "0x0", "0x")),
            Err(Web3Error::UnsupportedChain(_))
        ));
    }

    #[test]
    fn decodes_revert_reasons() {
        // require(false, "ERC20: transfer amount exceeds balance")
        let error = "0x08c379a0\
            0000000000000000000000000000000000000000000000000000000000000020\
            0000000000000000000000000000000000000000000000000000000000000026\
            45524332303a207472616e7366657220616d6f756e7420657863656564732062\
            616c616e63650000000000000000000000000000000000000000000000000000";
        let bytes: Bytes = error.parse().unwrap();
        assert_eq!(
            revert_reason(&bytes).as_deref(),
            Some("ERC20: transfer amount exceeds balance")
        );

        // Panic(0x11): arithmetic overflow.
        let bytes: Bytes = "0x4e487b71\
            0000000000000000000000000000000000000000000000000000000000000011"
            .parse()
            .unwrap();
        let reason = revert_reason(&bytes).unwrap();
        assert!(reason.starts_with("panic: "), "{reason}");
        assert!(reason.contains("overflow"), "{reason}");

        // A custom error: its selector.
        assert_eq!(
            revert_reason(&[0xe4, 0x50, 0xd3, 0x8c, 0, 1]).as_deref(),
            Some("custom error 0xe450d38c")
        );
        assert_eq!(revert_reason(&[]), None);
    }

    /// Answers JSON-RPC calls by method with whole `result` or `error`
    /// objects, which `MockTransport` can't give `data`.
    #[derive(Default)]
    struct Node {
        answers: Mutex<Vec<(String, Value)>>,
        calls: Mutex<Vec<Value>>,
    }

    impl Node {
        fn on(self, method: &str, reply: Value) -> Node {
            self.answers.lock().unwrap().push((method.into(), reply));
            self
        }
    }

    impl Transport for Node {
        fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, Web3Error>> {
            let call: Value = serde_json::from_slice(&request.body.unwrap()).unwrap();
            self.calls.lock().unwrap().push(call.clone());
            let method = call["method"].as_str().unwrap();
            let mut reply = self
                .answers
                .lock()
                .unwrap()
                .iter()
                .find(|(m, _)| m == method)
                .map(|(_, r)| r.clone())
                .unwrap_or_else(|| json!({ "error": { "code": -32601, "message": "no answer" } }));
            reply["jsonrpc"] = json!("2.0");
            reply["id"] = call["id"].clone();
            Box::pin(async move {
                Ok(HttpResponse {
                    status: 200,
                    body: reply.to_string().into_bytes(),
                })
            })
        }
    }

    fn simulate_on(node: Node, payload: TransactionPayload) -> (Simulation, Vec<Value>) {
        let node = Arc::new(node);
        let client =
            EvmClient::with_transport(ChainId::ETHEREUM, "http://node", node.clone()).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let simulation = rt.block_on(simulate(&client, &payload)).unwrap();
        let calls = node.calls.lock().unwrap().clone();
        (simulation, calls)
    }

    #[test]
    fn simulates_a_transaction_that_would_succeed() {
        let node = Node::default()
            .on("eth_call", json!({ "result": "0x" }))
            .on("eth_estimateGas", json!({ "result": "0x5208" }));
        let (simulation, calls) = simulate_on(node, tx(Some(TO), "0x1", "0x"));
        assert_eq!(simulation, Simulation::success(Some(21000)));
        assert_eq!(calls[0]["method"], "eth_call");
        assert_eq!(calls[0]["params"][1], "latest");
        assert_eq!(calls[1]["method"], "eth_estimateGas");
        assert!(calls[1]["params"][0].get("gas").is_none());
    }

    #[test]
    fn simulates_a_revert_with_its_reason() {
        let output = Revert::from("ERC20: transfer amount exceeds balance").abi_encode();
        let node = Node::default().on(
            "eth_call",
            json!({ "error": { "code": 3, "message": "execution reverted", "data": data(output) } }),
        );
        let calldata = data(
            transferCall {
                to: addr(TO),
                amount: U256::MAX,
            }
            .abi_encode(),
        );
        let (simulation, calls) = simulate_on(node, tx(Some(USDC), "0x0", &calldata));
        assert!(!simulation.success);
        assert_eq!(
            simulation.error.as_deref(),
            Some("execution reverted: ERC20: transfer amount exceeds balance")
        );
        assert_eq!(calls.len(), 1);
    }

    #[test]
    fn simulates_a_failure_without_revert_data() {
        let node = Node::default()
            .on("eth_call", json!({ "result": "0x" }))
            .on(
                "eth_estimateGas",
                json!({ "error": { "code": -32000, "message": "insufficient funds for gas * price + value" } }),
            );
        let (simulation, _) = simulate_on(node, tx(Some(TO), "0x1", "0x"));
        assert_eq!(
            simulation,
            Simulation::failure("insufficient funds for gas * price + value")
        );

        // Panic data nested one level, as some nodes send it.
        let panic = Panic::from(U256::from(0x11u8)).abi_encode();
        let node = Node::default().on(
            "eth_call",
            json!({ "error": { "code": -32015, "message": "VM error", "data": { "data": data(panic) } } }),
        );
        let (simulation, _) = simulate_on(node, tx(Some(TO), "0x1", "0x"));
        assert!(
            simulation
                .error
                .unwrap()
                .starts_with("execution reverted: panic: ")
        );
    }
}
