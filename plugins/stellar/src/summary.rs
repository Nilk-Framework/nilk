//! What a Stellar transaction does, for the confirmation sheet (#71), and
//! the checks Horizon allows before signing it (#72).
//!
//! [`summarize`] reads a `TransactionEnvelope` (as [`prepare`] makes it,
//! or as a dapp sends it) into a [`TxSummary`]. [`simulate`] loads the
//! accounts it touches from Horizon and runs [`check_transaction`] on
//! them: the account and sequence number, the fee and the amounts sent
//! against the balances, and the destinations. Soroban operations aren't
//! simulated.
//!
//! [`prepare`]: crate::prepare

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use nilk_web3::{
    Amount, ChainId, Severity, Simulation, TransactionPayload, TxAction, TxSummary, Warning,
    WarningKind, Web3Error,
};

use crate::horizon::{Account, HorizonClient};
use crate::xdr::StellarAsset;
use crate::xdr_decode::{
    DecodedTx, Memo, OpBody, SetOptions, SignerKey, TrustAsset, asset_name, base_account,
    decode_envelope,
};

/// Decimals of every Stellar amount.
const DECIMALS: u8 = 7;
/// The base reserve, in stroops: an account holds at least two of these,
/// plus one per trustline, offer, signer or data entry.
const BASE_RESERVE: i64 = 5_000_000;
/// The lowest fee per operation, in stroops.
const MIN_FEE: i64 = 100;

const AUTH_REQUIRED: u32 = 1;
const AUTH_REVOCABLE: u32 = 2;
const AUTH_IMMUTABLE: u32 = 4;
const AUTH_CLAWBACK_ENABLED: u32 = 8;

/// Decodes a Stellar transaction on `chain` into a [`TxSummary`].
///
/// `payload` holds a `TransactionEnvelope`: v1, v0, or a fee bump, which
/// is summarized as its inner transaction with the outer fee. A JSON
/// string of base64 XDR is accepted too.
pub fn summarize(chain: &ChainId, payload: &TransactionPayload) -> Result<TxSummary, Web3Error> {
    let tx = decode_envelope(&envelope_bytes(payload)?)?;
    let mut summary = TxSummary::new(chain.clone());
    summary.from = Some(tx.source.clone());
    summary.fee = Some(Amount::native(tx.fee, DECIMALS, "XLM"));
    summary.memo = memo_text(&tx.memo);
    if let Some(payer) = &tx.fee_source
        && base_account(payer) != base_account(&tx.source)
    {
        summary.actions.push(TxAction::Other {
            description: format!("{payer} pays the fee"),
        });
    }
    let signer = base_account(&tx.source);
    for op in &tx.operations {
        // The account an operation acts for, when not the signer's.
        let other = op
            .source
            .as_ref()
            .filter(|s| base_account(s) != signer)
            .cloned();
        let actor = other.as_deref().unwrap_or(&tx.source);
        let mut action = match &op.body {
            OpBody::CreateAccount {
                destination,
                starting_balance,
            } => TxAction::Transfer {
                from: other.clone(),
                to: destination.clone(),
                amount: amount(&StellarAsset::Native, *starting_balance),
            },
            OpBody::Payment {
                destination,
                asset,
                amount: sent,
            } => TxAction::Transfer {
                from: other.clone(),
                to: destination.clone(),
                amount: amount(asset, *sent),
            },
            OpBody::PathPaymentStrictReceive {
                send_asset,
                send_max,
                destination,
                dest_asset,
                dest_amount,
            } => TxAction::Exchange {
                to: destination.clone(),
                send: amount(send_asset, *send_max),
                receive: amount(dest_asset, *dest_amount),
            },
            OpBody::PathPaymentStrictSend {
                send_asset,
                send_amount,
                destination,
                dest_asset,
                dest_min,
            } => TxAction::Exchange {
                to: destination.clone(),
                send: amount(send_asset, *send_amount),
                receive: amount(dest_asset, *dest_min),
            },
            OpBody::ChangeTrust { asset, limit } => {
                let name = trust_name(asset);
                if *limit == 0 {
                    summary.warn(Warning::new(
                        WarningKind::Irreversible,
                        Severity::Caution,
                        format!(
                            "This removes the trustline to {name}: {actor} can't hold it until it trusts it again."
                        ),
                    ));
                }
                TxAction::Trust {
                    asset: trust_id(asset),
                    limit: (*limit != i64::MAX).then(|| crate::format_amount(*limit)),
                }
            }
            OpBody::SetOptions(options) => {
                let (description, dangerous) = describe_options(options);
                if let Some(clear) = options.clear_flags
                    && clear & (AUTH_REQUIRED | AUTH_REVOCABLE | AUTH_CLAWBACK_ENABLED) != 0
                {
                    summary.warn(Warning::new(
                        WarningKind::Irreversible,
                        Severity::Caution,
                        format!(
                            "This clears {actor}'s authorization flags: holders of its assets may no longer need its approval."
                        ),
                    ));
                }
                if let Some(set) = options.set_flags
                    && set & AUTH_IMMUTABLE != 0
                {
                    summary.warn(Warning::new(
                        WarningKind::Irreversible,
                        Severity::Caution,
                        format!(
                            "This makes {actor}'s flags permanent: they can never change again."
                        ),
                    ));
                }
                TxAction::AccountChange {
                    description,
                    dangerous,
                }
            }
            OpBody::AccountMerge { destination } => {
                summary.warn(Warning::new(
                    WarningKind::Irreversible,
                    Severity::Danger,
                    format!(
                        "This sends all of {actor}'s XLM to {destination} and deletes the account."
                    ),
                ));
                TxAction::Other {
                    description: format!("Sends all XLM to {destination} and deletes the account"),
                }
            }
            OpBody::InvokeContract { contract, function } => TxAction::Call {
                contract: contract.clone(),
                function: Some(function.clone()),
                value: None,
            },
            OpBody::Other(description) => TxAction::Other {
                description: description.clone(),
            },
        };
        if let Some(other) = &other {
            match &mut action {
                TxAction::AccountChange { description, .. } | TxAction::Other { description } => {
                    *description = format!("For {other}: {description}");
                }
                TxAction::Transfer { .. } => {}
                _ => {
                    summary.actions.push(action);
                    action = TxAction::Other {
                        description: format!("The action above is made by {other}"),
                    };
                }
            }
        }
        summary.actions.push(action);
    }
    Ok(summary)
}

/// Checks a Stellar transaction against `horizon`'s view of the accounts
/// it touches: see [`check_transaction`].
pub async fn simulate(
    horizon: &HorizonClient,
    payload: &TransactionPayload,
) -> Result<Simulation, Web3Error> {
    let tx = decode_envelope(&envelope_bytes(payload)?)?;
    let mut accounts = HashMap::new();
    for address in touched(&tx) {
        let account = horizon.account(&address).await?;
        accounts.insert(address, account);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok(check(&tx, &accounts, now))
}

/// The checks [`simulate`] runs, on accounts already loaded.
///
/// `accounts` maps `G…` addresses to what Horizon said (`None`: no such
/// account); an address it doesn't hold isn't checked. `now` is in
/// seconds since the Unix epoch, for the time bounds.
///
/// It fails when the source account doesn't exist, the sequence number
/// isn't the next one, the transaction expired, the fee is below the
/// minimum, an account can't pay what it sends plus the fee and its
/// reserve, a destination doesn't exist or doesn't trust the asset, or a
/// new account already exists.
pub fn check_transaction(
    payload: &TransactionPayload,
    accounts: &HashMap<String, Option<Account>>,
    now: u64,
) -> Result<Simulation, Web3Error> {
    let tx = decode_envelope(&envelope_bytes(payload)?)?;
    Ok(check(&tx, accounts, now))
}

/// The bytes of the envelope in `payload`.
fn envelope_bytes(payload: &TransactionPayload) -> Result<Vec<u8>, Web3Error> {
    match payload {
        TransactionPayload::Bytes(bytes) => Ok(bytes.clone()),
        TransactionPayload::Json(serde_json::Value::String(text)) => BASE64
            .decode(text.trim())
            .map_err(|e| Web3Error::InvalidRequest(format!("not base64 XDR: {e}"))),
        _ => Err(Web3Error::InvalidRequest(
            "a Stellar transaction is TransactionEnvelope XDR".into(),
        )),
    }
}

/// The `G…` addresses whose accounts the checks need.
fn touched(tx: &DecodedTx) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |address: &str| {
        let address = base_account(address);
        if !out.contains(&address) {
            out.push(address);
        }
    };
    add(&tx.source);
    if let Some(payer) = &tx.fee_source {
        add(payer);
    }
    for op in &tx.operations {
        if let Some(source) = &op.source {
            add(source);
        }
        match &op.body {
            OpBody::CreateAccount { destination, .. }
            | OpBody::Payment { destination, .. }
            | OpBody::PathPaymentStrictReceive { destination, .. }
            | OpBody::PathPaymentStrictSend { destination, .. }
            | OpBody::AccountMerge { destination } => add(destination),
            _ => {}
        }
    }
    out
}

/// The asset key Horizon's balances use: `None` for lumens.
fn balance_key(asset: &StellarAsset) -> Option<String> {
    match asset {
        StellarAsset::Native => None,
        StellarAsset::Issued { code, issuer } => Some(format!("{code}:{issuer}")),
    }
}

fn check(tx: &DecodedTx, accounts: &HashMap<String, Option<Account>>, now: u64) -> Simulation {
    let mut problems = Vec::new();
    let mut logs = Vec::new();
    let source = base_account(&tx.source);

    // The account and its sequence number.
    match accounts.get(&source) {
        Some(None) => problems.push(format!("the account {source} doesn't exist")),
        Some(Some(account)) => {
            let next = account.sequence.saturating_add(1);
            let ok = match tx.min_sequence {
                None => tx.sequence == next,
                Some(min) => min <= account.sequence && account.sequence < tx.sequence,
            };
            if !ok {
                problems.push(if tx.sequence <= account.sequence {
                    format!(
                        "the sequence number {} is stale (the account is at {}): build the transaction again",
                        tx.sequence, account.sequence
                    )
                } else {
                    format!(
                        "the sequence number {} is ahead of the account's next one, {next}",
                        tx.sequence
                    )
                });
            }
        }
        None => {}
    }

    if let Some(payer) = &tx.fee_source {
        let payer = base_account(payer);
        if payer != source && matches!(accounts.get(&payer), Some(None)) {
            problems.push(format!("the fee payer {payer} doesn't exist"));
        }
    }

    // Time bounds.
    if let Some((min, max)) = tx.time_bounds {
        if max != 0 && max < now {
            problems.push("the transaction has expired".to_owned());
        } else if min > now {
            problems.push("the transaction isn't valid yet".to_owned());
        }
    }

    // The fee.
    let ops = tx.operations.len() as i64 + i64::from(tx.fee_source.is_some());
    if tx.fee < MIN_FEE * ops {
        problems.push(format!(
            "the fee of {} XLM is below the minimum of {} XLM",
            crate::format_amount(tx.fee),
            crate::format_amount(MIN_FEE * ops)
        ));
    }

    // What each account sends, by asset, and which accounts merge away.
    let mut spends: HashMap<(String, Option<String>), i64> = HashMap::new();
    let mut merged = HashSet::new();
    let mut created = HashSet::new();
    let payer = base_account(tx.fee_source.as_deref().unwrap_or(&tx.source));
    *spends.entry((payer, None)).or_default() += tx.fee;
    let mut spend = |actor: &str, asset: &StellarAsset, amount: i64| {
        if let StellarAsset::Issued { issuer, .. } = asset
            && issuer == actor
        {
            return; // an issuer can send any amount of its own asset
        }
        let entry = spends
            .entry((actor.to_owned(), balance_key(asset)))
            .or_default();
        *entry = entry.saturating_add(amount);
    };

    for op in &tx.operations {
        let actor = base_account(op.source.as_deref().unwrap_or(&tx.source));
        if op.source.is_some() && actor != source && matches!(accounts.get(&actor), Some(None)) {
            problems.push(format!("the account {actor} doesn't exist"));
        }
        match &op.body {
            OpBody::CreateAccount {
                destination,
                starting_balance,
            } => {
                spend(&actor, &StellarAsset::Native, *starting_balance);
                if matches!(accounts.get(destination), Some(Some(_))) {
                    problems.push(format!(
                        "{destination} already exists: send it a payment instead"
                    ));
                }
                if *starting_balance < 2 * BASE_RESERVE {
                    problems.push(format!(
                        "a new account needs at least {} XLM",
                        crate::format_amount(2 * BASE_RESERVE)
                    ));
                }
                created.insert(destination.clone());
            }
            OpBody::Payment {
                destination,
                asset,
                amount,
            } => {
                spend(&actor, asset, *amount);
                check_destination(destination, asset, true, accounts, &created, &mut problems);
            }
            OpBody::PathPaymentStrictReceive {
                send_asset,
                send_max,
                destination,
                dest_asset,
                ..
            } => {
                spend(&actor, send_asset, *send_max);
                check_destination(
                    destination,
                    dest_asset,
                    false,
                    accounts,
                    &created,
                    &mut problems,
                );
            }
            OpBody::PathPaymentStrictSend {
                send_asset,
                send_amount,
                destination,
                dest_asset,
                ..
            } => {
                spend(&actor, send_asset, *send_amount);
                check_destination(
                    destination,
                    dest_asset,
                    false,
                    accounts,
                    &created,
                    &mut problems,
                );
            }
            OpBody::AccountMerge { destination } => {
                let to = base_account(destination);
                if matches!(accounts.get(&to), Some(None)) && !created.contains(&to) {
                    problems.push(format!("{to} doesn't exist, so nothing can merge into it"));
                }
                merged.insert(actor);
            }
            OpBody::InvokeContract { .. } => {
                logs.push("Soroban operations weren't simulated".to_owned());
            }
            _ => {}
        }
    }

    // Balances.
    let mut spends: Vec<_> = spends.into_iter().collect();
    spends.sort();
    for ((actor, asset), needed) in spends {
        let Some(Some(account)) = accounts.get(&actor) else {
            continue;
        };
        let held = account
            .balances
            .iter()
            .find(|b| b.asset == asset)
            .map(|b| b.amount);
        match &asset {
            None => {
                if merged.contains(&actor) {
                    continue;
                }
                // A lower bound: Horizon's account doesn't list offers,
                // signers or data entries, which need reserves too.
                let trustlines = account
                    .balances
                    .iter()
                    .filter(|b| b.asset.is_some())
                    .count();
                let reserve = (2 + trustlines as i64) * BASE_RESERVE;
                let available = held.unwrap_or(0) - reserve;
                if needed > available {
                    problems.push(format!(
                        "{actor} has {} XLM to spend above its reserve and this needs {} XLM",
                        crate::format_amount(available.max(0)),
                        crate::format_amount(needed)
                    ));
                }
            }
            Some(key) => {
                let code = key.split(':').next().unwrap_or(key);
                match held {
                    None => problems.push(format!("{actor} doesn't hold {code}")),
                    Some(held) if held < needed => problems.push(format!(
                        "{actor} has {} {code} and this sends {}",
                        crate::format_amount(held),
                        crate::format_amount(needed)
                    )),
                    Some(_) => {}
                }
            }
        }
    }

    let fee = Some(Amount::native(tx.fee, DECIMALS, "XLM"));
    let mut simulation = if problems.is_empty() {
        Simulation::success(None)
    } else {
        Simulation::failure(problems.join("; "))
    };
    simulation.fee = fee;
    simulation.logs = logs;
    simulation
}

/// Checks that `destination` can receive `asset`.
fn check_destination(
    destination: &str,
    asset: &StellarAsset,
    plain_payment: bool,
    accounts: &HashMap<String, Option<Account>>,
    created: &HashSet<String>,
    problems: &mut Vec<String>,
) {
    let to = base_account(destination);
    if created.contains(&to) {
        if let StellarAsset::Issued { code, issuer } = asset
            && *issuer != to
        {
            problems.push(format!("{to} is new and has no trustline to {code}"));
        }
        return;
    }
    match accounts.get(&to) {
        Some(None) => problems.push(
            if plain_payment && *asset == StellarAsset::Native {
                format!(
                    "{to} doesn't exist yet: create it with a create-account operation (at least {} XLM) instead of a payment",
                    crate::format_amount(2 * BASE_RESERVE)
                )
            } else {
                format!("{to} doesn't exist yet")
            },
        ),
        Some(Some(account)) => {
            if let StellarAsset::Issued { code, issuer } = asset
                && *issuer != to
                && !account.balances.iter().any(|b| b.asset == balance_key(asset))
            {
                problems.push(format!("{to} has no trustline to {code}"));
            }
        }
        None => {}
    }
}

/// `amount` stroops of `asset`.
fn amount(asset: &StellarAsset, amount: i64) -> Amount {
    match asset {
        StellarAsset::Native => Amount::native(amount, DECIMALS, "XLM"),
        StellarAsset::Issued { code, issuer } => {
            Amount::token(amount, DECIMALS, code.clone(), format!("{code}:{issuer}"))
        }
    }
}

/// `CODE:ISSUER`, or the two assets of a pool.
fn trust_id(asset: &TrustAsset) -> String {
    match asset {
        TrustAsset::Asset(StellarAsset::Native) => "XLM".to_owned(),
        TrustAsset::Asset(StellarAsset::Issued { code, issuer }) => format!("{code}:{issuer}"),
        TrustAsset::PoolShare(a, b) => format!(
            "pool shares of {}/{}",
            balance_key(a).unwrap_or_else(|| "XLM".into()),
            balance_key(b).unwrap_or_else(|| "XLM".into())
        ),
    }
}

/// A trustline's asset for a sentence.
fn trust_name(asset: &TrustAsset) -> String {
    match asset {
        TrustAsset::Asset(asset) => asset_name(asset).to_owned(),
        TrustAsset::PoolShare(a, b) => {
            format!("the {}/{} pool", asset_name(a), asset_name(b))
        }
    }
}

fn memo_text(memo: &Memo) -> Option<String> {
    match memo {
        Memo::None => None,
        Memo::Text(bytes) => Some(match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => hex(bytes),
        }),
        Memo::Id(id) => Some(id.to_string()),
        Memo::Hash(hash) => Some(format!("hash {}", hex(hash))),
        Memo::Return(hash) => Some(format!("return {}", hex(hash))),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn flag_names(flags: u32) -> String {
    let names: Vec<&str> = [
        (AUTH_REQUIRED, "auth required"),
        (AUTH_REVOCABLE, "auth revocable"),
        (AUTH_IMMUTABLE, "auth immutable"),
        (AUTH_CLAWBACK_ENABLED, "clawback enabled"),
    ]
    .iter()
    .filter(|(bit, _)| flags & bit != 0)
    .map(|(_, name)| *name)
    .collect();
    if names.is_empty() {
        format!("{flags:#x}")
    } else {
        names.join(", ")
    }
}

/// A set-options operation in plain words, and whether it can hand the
/// account to someone else (signers, thresholds, the master weight).
fn describe_options(o: &SetOptions) -> (String, bool) {
    let mut parts = Vec::new();
    let mut dangerous = false;
    if let Some((key, weight)) = &o.signer {
        dangerous = true;
        let key = match key {
            SignerKey::Ed25519(address) => address.clone(),
            SignerKey::PreAuthTx(hash) => format!("pre-authorized transaction {}", hex(hash)),
            SignerKey::HashX(hash) => format!("hash {}", hex(hash)),
            SignerKey::SignedPayload(address) => format!("{address} (signed payload)"),
        };
        parts.push(if *weight == 0 {
            format!("removes signer {key}")
        } else {
            format!("sets signer {key} with weight {weight}")
        });
    }
    if let Some(weight) = o.master_weight {
        dangerous = true;
        parts.push(if weight == 0 {
            "disables the master key".to_owned()
        } else {
            format!("sets the master key's weight to {weight}")
        });
    }
    for (value, name) in [
        (o.low_threshold, "low"),
        (o.med_threshold, "medium"),
        (o.high_threshold, "high"),
    ] {
        if let Some(value) = value {
            dangerous = true;
            parts.push(format!("sets the {name} threshold to {value}"));
        }
    }
    if let Some(flags) = o.set_flags {
        parts.push(format!("sets the flags {}", flag_names(flags)));
    }
    if let Some(flags) = o.clear_flags {
        parts.push(format!("clears the flags {}", flag_names(flags)));
    }
    if let Some(dest) = &o.inflation_dest {
        parts.push(format!("sets the inflation destination to {dest}"));
    }
    if let Some(domain) = &o.home_domain {
        parts.push(if domain.is_empty() {
            "clears the home domain".to_owned()
        } else {
            format!("sets the home domain to {domain}")
        });
    }
    let text = if parts.is_empty() {
        "Changes no account options".to_owned()
    } else {
        let text = parts.join(", ");
        let mut chars = text.chars();
        let first = chars
            .next()
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or_default();
        format!("{first}{}", chars.as_str())
    };
    (text, dangerous)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::horizon::AccountBalance;
    use crate::xdr::{Operation, Transaction};
    use crate::xdr_decode::contract;

    // Made with js-stellar-base 12.1.1 from the keys whose seeds are 32
    // bytes of 1, 2 and 3: A signs, B issues USDC and LONGCODE, C
    // receives. Sequence 42, base fee 100.
    const A: &str = "GCFIRY65OQE7DFP5KLNS2PF2LVZMUZYJX4OZIEQ36N2IQANUB5XVYOJR";
    const B: &str = "GCATS5YOVB6ROX2WUNKGNQ2MP3GMXDMKSG2O4N5CLX3A6W4PZGZZI55U";
    const C: &str = "GDWUSKGGFDI4FRXK5EBTRECZSVQSSWJHHJOGH6JWG3AUMFFMQ435DIAG";

    /// Path payment strict receive: up to 10 XLM for 5 USDC, via LONGCODE.
    const PATH_RECEIVE: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAgAAAAAAAAAABfXhAAAAAADtSSjGKNHCxurpAziQWZVhKVknOlxj+TY2wUYUrIc30QAAAAFVU0RDAAAAAIE5dw6ofRdfVqNUZsNMfszLjYqRtO43ol32D1uPybOUAAAAAAL68IAAAAABAAAAAkxPTkdDT0RFAAAAAAAAAACBOXcOqH0XX1ajVGbDTH7My42KkbTuN6Jd9g9bj8mzlAAAAAAAAAAA";
    /// Path payment strict send: 2.5 USDC for at least 20 XLM.
    const PATH_SEND: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAADQAAAAFVU0RDAAAAAIE5dw6ofRdfVqNUZsNMfszLjYqRtO43ol32D1uPybOUAAAAAAF9eEAAAAAA7UkoxijRwsbq6QM4kFmVYSlZJzpcY/k2NsFGFKyHN9EAAAAAAAAAAAvrwgAAAAAAAAAAAAAAAAA=";
    /// Set options: signer C weight 1, master weight 0, thresholds 1/2/2, home domain.
    const SET_OPTIONS: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAABQAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAQAAAAEAAAABAAAAAgAAAAEAAAACAAAAAQAAAAtleGFtcGxlLmNvbQAAAAABAAAAAO1JKMYo0cLG6ukDOJBZlWEpWSc6XGP5NjbBRhSshzfRAAAAAQAAAAAAAAAA";
    /// Set options: home domain only.
    const SET_DOMAIN: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAABQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABAAAAC2V4YW1wbGUuY29tAAAAAAAAAAAAAAAAAA==";
    /// Set options: clears AUTH_REVOCABLE.
    const SET_CLEAR: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAABQAAAAAAAAABAAAAAgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA==";
    /// Account merge into C.
    const MERGE: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAACAAAAADtSSjGKNHCxurpAziQWZVhKVknOlxj+TY2wUYUrIc30QAAAAAAAAAA";
    /// Manage sell offer: 3 XLM for USDC at 0.5.
    const OFFER: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAwAAAAAAAAABVVNEQwAAAACBOXcOqH0XX1ajVGbDTH7My42KkbTuN6Jd9g9bj8mzlAAAAAABycOAAAAAAQAAAAIAAAAAAAAAAAAAAAAAAAAA";
    /// invoke_host_function: transfer(5) on contract 0x07...
    const INVOKE: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAGAAAAAAAAAABBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcAAAAIdHJhbnNmZXIAAAABAAAAAwAAAAUAAAAAAAAAAAAAAAA=";
    /// Payment of 1 USDC to C, memo id 12345.
    const MEMO_ID: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAgAAAAAAADA5AAAAAQAAAAAAAAABAAAAAO1JKMYo0cLG6ukDOJBZlWEpWSc6XGP5NjbBRhSshzfRAAAAAVVTREMAAAAAgTl3Dqh9F19Wo1Rmw0x+zMuNipG07jeiXfYPW4/Js5QAAAAAAJiWgAAAAAAAAAAA";
    /// Bump sequence, memo hash 0xab...
    const MEMO_HASH: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAA6urq6urq6urq6urq6urq6urq6urq6urq6urq6urq6urAAAAAQAAAAAAAAALAAAAAAAAAGMAAAAAAAAAAA==";
    /// Bump sequence, memo return 0xcd...
    const MEMO_RETURN: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAABM3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3Nzc3NAAAAAQAAAAAAAAALAAAAAAAAAGMAAAAAAAAAAA==";
    /// Ops for C: remove the LONGCODE trustline, pay B 1 XLM.
    const OWN_SOURCE: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAMgAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAIAAAABAAAAAO1JKMYo0cLG6ukDOJBZlWEpWSc6XGP5NjbBRhSshzfRAAAABgAAAAJMT05HQ09ERQAAAAAAAAAAgTl3Dqh9F19Wo1Rmw0x+zMuNipG07jeiXfYPW4/Js5QAAAAAAAAAAAAAAAEAAAAA7UkoxijRwsbq6QM4kFmVYSlZJzpcY/k2NsFGFKyHN9EAAAABAAAAAIE5dw6ofRdfVqNUZsNMfszLjYqRtO43ol32D1uPybOUAAAAAAAAAAAAmJaAAAAAAAAAAAA=";
    /// Payment of 1 XLM to C with v2 preconditions: time bounds 0..2000000000, ledger bounds, min sequence 40.
    const V2: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAIAAAABAAAAAAAAAAAAAAAAdzWUAAAAAAEAAAABAAAAAAAAAAEAAAAAAAAAKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAQAAAAAAAAABAAAAAO1JKMYo0cLG6ukDOJBZlWEpWSc6XGP5NjbBRhSshzfRAAAAAAAAAAAAmJaAAAAAAAAAAAA=";
    /// Payment of 1 XLM to C, memo text "hello", signed by A.
    const SIGNED: &str = "AAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAQAAAAVoZWxsbwAAAAAAAAEAAAAAAAAAAQAAAADtSSjGKNHCxurpAziQWZVhKVknOlxj+TY2wUYUrIc30QAAAAAAAAAAAJiWgAAAAAAAAAABtA9vXAAAAED3dRxtqrwbrsZ+nBGwTjC3sqZJ0v6g17lrMmcGAwfYrr3br2pfPtoFxRh8rhf5IO5mvDLaTL/oW8SjeB4vg/AP";
    /// SIGNED wrapped in a fee bump paid by B, fee 400.
    const FEE_BUMP: &str = "AAAABQAAAACBOXcOqH0XX1ajVGbDTH7My42KkbTuN6Jd9g9bj8mzlAAAAAAAAAGQAAAAAgAAAACKiOPddAnxlf1S2y08ul1yymcJvx2UEhvzdIgBtA9vXAAAAGQAAAAAAAAAKgAAAAEAAAAAAAAAAAAAAAAAAAAAAAAAAQAAAAVoZWxsbwAAAAAAAAEAAAAAAAAAAQAAAADtSSjGKNHCxurpAziQWZVhKVknOlxj+TY2wUYUrIc30QAAAAAAAAAAAJiWgAAAAAAAAAABtA9vXAAAAED3dRxtqrwbrsZ+nBGwTjC3sqZJ0v6g17lrMmcGAwfYrr3br2pfPtoFxRh8rhf5IO5mvDLaTL/oW8SjeB4vg/APAAAAAAAAAAGPybOUAAAAQE9kpCpx7kMGRGzx+IO+UGmnxiFbdpdHSoOTVkLY0p5bK/0b3G2FGfYg6SpSp56ZSzpTnKEPbcR/arA/1cJMWQU=";
    /// A v0 envelope: payment of 1 XLM to C.
    const V0: &str = "AAAAAIqI4910CfGV/VLbLTy6XXLKZwm/HZQSG/N0iAG0D29cAAAAZAAAAAAAAAAqAAAAAAAAAAAAAAABAAAAAAAAAAEAAAAA7UkoxijRwsbq6QM4kFmVYSlZJzpcY/k2NsFGFKyHN9EAAAAAAAAAAACYloAAAAAAAAAAAA==";

    const XLM: i64 = crate::STROOPS_PER_UNIT;

    fn fixture(base64: &str) -> TransactionPayload {
        TransactionPayload::Bytes(BASE64.decode(base64).unwrap())
    }

    fn summary(base64: &str) -> TxSummary {
        summarize(&ChainId::STELLAR_TESTNET, &fixture(base64)).unwrap()
    }

    fn built(operations: Vec<Operation>, memo: Option<&str>) -> TransactionPayload {
        // The minimum: 100 stroops per operation.
        let fee = 100 * operations.len().max(1) as u32;
        let tx = Transaction {
            source: A.into(),
            fee,
            sequence: 42,
            time_bounds: Some((0, 0)),
            memo: memo.map(Into::into),
            operations,
        };
        TransactionPayload::Bytes(tx.to_envelope_xdr().unwrap())
    }

    fn usdc() -> StellarAsset {
        StellarAsset::Issued {
            code: "USDC".into(),
            issuer: B.into(),
        }
    }

    #[test]
    fn summarizes_a_payment() {
        let payload = built(
            vec![Operation::Payment {
                destination: C.into(),
                asset: StellarAsset::Native,
                amount: 15 * XLM / 10,
            }],
            Some("rent"),
        );
        let s = summarize(&ChainId::STELLAR_TESTNET, &payload).unwrap();
        assert_eq!(s.chain, ChainId::STELLAR_TESTNET);
        assert_eq!(s.from.as_deref(), Some(A));
        assert_eq!(s.memo.as_deref(), Some("rent"));
        assert_eq!(s.fee, Some(Amount::native(100, 7, "XLM")));
        assert_eq!(
            s.actions,
            vec![TxAction::Transfer {
                from: None,
                to: C.into(),
                amount: Amount::native(15_000_000, 7, "XLM"),
            }]
        );
        assert!(s.warnings.is_empty());
    }

    #[test]
    fn summarizes_an_issued_payment_and_a_memo_id() {
        let s = summary(MEMO_ID);
        assert_eq!(s.memo.as_deref(), Some("12345"));
        assert_eq!(
            s.actions,
            vec![TxAction::Transfer {
                from: None,
                to: C.into(),
                amount: Amount::token(XLM, 7, "USDC", format!("USDC:{B}")),
            }]
        );
    }

    #[test]
    fn summarizes_create_account_as_a_transfer() {
        let payload = built(
            vec![Operation::CreateAccount {
                destination: C.into(),
                starting_balance: 2 * XLM,
            }],
            None,
        );
        let s = summarize(&ChainId::STELLAR, &payload).unwrap();
        assert_eq!(s.memo, None);
        assert_eq!(
            s.actions,
            vec![TxAction::Transfer {
                from: None,
                to: C.into(),
                amount: Amount::native(2 * XLM, 7, "XLM"),
            }]
        );
    }

    #[test]
    fn summarizes_change_trust() {
        let trust = |limit| {
            summarize(
                &ChainId::STELLAR,
                &built(
                    vec![Operation::ChangeTrust {
                        asset: usdc(),
                        limit,
                    }],
                    None,
                ),
            )
            .unwrap()
        };
        let s = trust(i64::MAX);
        assert_eq!(
            s.actions,
            vec![TxAction::Trust {
                asset: format!("USDC:{B}"),
                limit: None,
            }]
        );
        assert!(s.warnings.is_empty());

        let s = trust(1000 * XLM);
        assert_eq!(
            s.actions,
            vec![TxAction::Trust {
                asset: format!("USDC:{B}"),
                limit: Some("1000".into()),
            }]
        );

        let s = trust(0);
        assert_eq!(
            s.actions,
            vec![TxAction::Trust {
                asset: format!("USDC:{B}"),
                limit: Some("0".into()),
            }]
        );
        assert_eq!(s.warnings[0].kind, WarningKind::Irreversible);
        assert_eq!(s.warnings[0].severity, Severity::Caution);
    }

    #[test]
    fn summarizes_path_payments_as_exchanges() {
        let s = summary(PATH_RECEIVE);
        assert_eq!(
            s.actions,
            vec![TxAction::Exchange {
                to: C.into(),
                send: Amount::native(10 * XLM, 7, "XLM"),
                receive: Amount::token(5 * XLM, 7, "USDC", format!("USDC:{B}")),
            }]
        );
        let s = summary(PATH_SEND);
        assert_eq!(
            s.actions,
            vec![TxAction::Exchange {
                to: C.into(),
                send: Amount::token(25 * XLM / 10, 7, "USDC", format!("USDC:{B}")),
                receive: Amount::native(20 * XLM, 7, "XLM"),
            }]
        );
    }

    #[test]
    fn flags_dangerous_set_options() {
        let s = summary(SET_OPTIONS);
        let TxAction::AccountChange {
            description,
            dangerous,
        } = &s.actions[0]
        else {
            panic!("{:?}", s.actions)
        };
        assert!(dangerous);
        assert!(
            description.starts_with(&format!("Sets signer {C} with weight 1")),
            "{description}"
        );
        assert!(
            description.contains("disables the master key"),
            "{description}"
        );
        assert!(
            description.contains("sets the high threshold to 2"),
            "{description}"
        );
        assert!(
            description.contains("home domain to example.com"),
            "{description}"
        );
        let checked = s.check(&nilk_web3::Checks::default());
        assert_eq!(checked.warnings[0].kind, WarningKind::AccountTakeover);
        assert!(checked.is_dangerous());
    }

    #[test]
    fn a_home_domain_is_not_dangerous() {
        let s = summary(SET_DOMAIN);
        assert_eq!(
            s.actions,
            vec![TxAction::AccountChange {
                description: "Sets the home domain to example.com".into(),
                dangerous: false,
            }]
        );
        assert!(s.warnings.is_empty());
    }

    #[test]
    fn clearing_auth_flags_is_a_caution() {
        let s = summary(SET_CLEAR);
        assert_eq!(
            s.actions,
            vec![TxAction::AccountChange {
                description: "Clears the flags auth revocable".into(),
                dangerous: false,
            }]
        );
        assert_eq!(s.severity(), Some(Severity::Caution));
    }

    #[test]
    fn an_account_merge_is_a_danger() {
        let s = summary(MERGE);
        assert_eq!(
            s.actions,
            vec![TxAction::Other {
                description: format!("Sends all XLM to {C} and deletes the account"),
            }]
        );
        assert_eq!(s.warnings[0].kind, WarningKind::Irreversible);
        assert!(s.is_dangerous());
    }

    #[test]
    fn names_other_operations() {
        let s = summary(OFFER);
        assert_eq!(
            s.actions,
            vec![TxAction::Other {
                description: "Makes an offer to sell 3 XLM for USDC on the exchange".into(),
            }]
        );
        let s = summary(MEMO_HASH);
        assert_eq!(
            s.actions,
            vec![TxAction::Other {
                description: "Bumps the account's sequence number to 99".into(),
            }]
        );
    }

    #[test]
    fn a_contract_call_names_the_contract() {
        let s = summary(INVOKE);
        assert_eq!(
            s.actions,
            vec![TxAction::Call {
                contract: contract([7; 32]),
                function: Some("transfer".into()),
                value: None,
            }]
        );
        assert!(contract([7; 32]).starts_with('C'));
    }

    #[test]
    fn reads_every_memo_kind() {
        assert_eq!(summary(SIGNED).memo.as_deref(), Some("hello"));
        assert_eq!(summary(MEMO_ID).memo.as_deref(), Some("12345"));
        assert_eq!(
            summary(MEMO_HASH).memo,
            Some(format!("hash {}", "ab".repeat(32)))
        );
        assert_eq!(
            summary(MEMO_RETURN).memo,
            Some(format!("return {}", "cd".repeat(32)))
        );
        assert_eq!(summary(V0).memo, None);
    }

    #[test]
    fn mentions_an_operation_source() {
        let s = summary(OWN_SOURCE);
        assert_eq!(
            s.actions,
            vec![
                TxAction::Trust {
                    asset: format!("LONGCODE:{B}"),
                    limit: Some("0".into()),
                },
                TxAction::Other {
                    description: format!("The action above is made by {C}"),
                },
                TxAction::Transfer {
                    from: Some(C.into()),
                    to: B.into(),
                    amount: Amount::native(XLM, 7, "XLM"),
                },
            ]
        );
        assert!(s.warnings[0].message.contains(C));
    }

    #[test]
    fn unwraps_a_fee_bump() {
        let s = summary(FEE_BUMP);
        assert_eq!(s.from.as_deref(), Some(A));
        assert_eq!(s.fee, Some(Amount::native(400, 7, "XLM")));
        assert_eq!(s.memo.as_deref(), Some("hello"));
        assert_eq!(
            s.actions,
            vec![
                TxAction::Other {
                    description: format!("{B} pays the fee"),
                },
                TxAction::Transfer {
                    from: None,
                    to: C.into(),
                    amount: Amount::native(XLM, 7, "XLM"),
                },
            ]
        );
    }

    #[test]
    fn reads_v0_signed_and_v2_envelopes() {
        let payment = vec![TxAction::Transfer {
            from: None,
            to: C.into(),
            amount: Amount::native(XLM, 7, "XLM"),
        }];
        assert_eq!(summary(V0).actions, payment);
        assert_eq!(summary(V0).from.as_deref(), Some(A));
        assert_eq!(summary(SIGNED).actions, payment);
        assert_eq!(summary(V2).actions, payment);
        let tx = decode_envelope(&BASE64.decode(V2).unwrap()).unwrap();
        assert_eq!(tx.time_bounds, Some((0, 2_000_000_000)));
        assert_eq!(tx.min_sequence, Some(40));
        assert_eq!(tx.sequence, 42);
    }

    #[test]
    fn our_own_encoder_round_trips() {
        let payload = built(
            vec![
                Operation::Payment {
                    destination: C.into(),
                    asset: usdc(),
                    amount: 3,
                },
                Operation::ChangeTrust {
                    asset: usdc(),
                    limit: 7,
                },
                Operation::CreateAccount {
                    destination: B.into(),
                    starting_balance: 9,
                },
            ],
            Some("x"),
        );
        let TransactionPayload::Bytes(bytes) = &payload else {
            unreachable!()
        };
        let tx = decode_envelope(bytes).unwrap();
        assert_eq!(tx.source, A);
        assert_eq!(tx.fee, 100 * tx.operations.len() as i64);
        assert_eq!(tx.sequence, 42);
        assert_eq!(tx.time_bounds, Some((0, 0)));
        assert_eq!(tx.memo, Memo::Text(b"x".to_vec()));
        assert_eq!(
            tx.operations[0].body,
            OpBody::Payment {
                destination: C.into(),
                asset: usdc(),
                amount: 3,
            }
        );
        assert_eq!(
            tx.operations[1].body,
            OpBody::ChangeTrust {
                asset: TrustAsset::Asset(usdc()),
                limit: 7,
            }
        );
        assert_eq!(
            tx.operations[2].body,
            OpBody::CreateAccount {
                destination: B.into(),
                starting_balance: 9,
            }
        );
    }

    #[test]
    fn takes_base64_in_json_and_rejects_the_rest() {
        let payload = TransactionPayload::Json(serde_json::Value::String(V0.into()));
        assert!(summarize(&ChainId::STELLAR, &payload).is_ok());
        let payload = TransactionPayload::Json(serde_json::json!({ "to": C }));
        assert!(summarize(&ChainId::STELLAR, &payload).is_err());
        let mut truncated = BASE64.decode(PATH_SEND).unwrap();
        truncated.truncate(truncated.len() - 10);
        assert!(summarize(&ChainId::STELLAR, &TransactionPayload::Bytes(truncated)).is_err());
        let mut extra = BASE64.decode(V0).unwrap();
        extra.extend([0, 0, 0, 0]);
        assert!(summarize(&ChainId::STELLAR, &TransactionPayload::Bytes(extra)).is_err());
    }

    // The simulation checks.

    const NOW: u64 = 1_900_000_000;

    fn account(id: &str, sequence: i64, xlm: i64, issued: &[(&str, i64)]) -> Option<Account> {
        let mut balances = vec![AccountBalance {
            asset: None,
            amount: xlm,
            limit: None,
        }];
        for (asset, amount) in issued {
            balances.push(AccountBalance {
                asset: Some((*asset).to_owned()),
                amount: *amount,
                limit: Some(i64::MAX),
            });
        }
        Some(Account {
            id: id.into(),
            sequence,
            balances,
        })
    }

    fn accounts(list: Vec<(&str, Option<Account>)>) -> HashMap<String, Option<Account>> {
        list.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
    }

    fn sim(base64: &str, list: Vec<(&str, Option<Account>)>) -> Simulation {
        check_transaction(&fixture(base64), &accounts(list), NOW).unwrap()
    }

    fn error(s: &Simulation) -> &str {
        assert!(!s.success, "{s:?}");
        s.error.as_deref().unwrap()
    }

    #[test]
    fn a_good_payment_passes() {
        let s = sim(
            SIGNED,
            vec![
                (A, account(A, 41, 100 * XLM, &[])),
                (C, account(C, 1, XLM, &[])),
            ],
        );
        assert!(s.success, "{s:?}");
        assert_eq!(s.fee, Some(Amount::native(100, 7, "XLM")));
    }

    #[test]
    fn unknown_accounts_are_not_checked() {
        assert!(sim(SIGNED, vec![]).success);
    }

    #[test]
    fn a_missing_source_fails() {
        let s = sim(SIGNED, vec![(A, None)]);
        assert!(error(&s).contains("doesn't exist"));
    }

    #[test]
    fn a_stale_or_early_sequence_fails() {
        let s = sim(SIGNED, vec![(A, account(A, 42, 100 * XLM, &[]))]);
        assert!(error(&s).contains("stale"));
        let s = sim(SIGNED, vec![(A, account(A, 30, 100 * XLM, &[]))]);
        assert!(error(&s).contains("ahead"));
    }

    #[test]
    fn a_min_sequence_allows_a_gap() {
        let s = sim(V2, vec![(A, account(A, 40, 100 * XLM, &[]))]);
        assert!(s.success, "{s:?}");
        let s = sim(V2, vec![(A, account(A, 39, 100 * XLM, &[]))]);
        assert!(error(&s).contains("ahead"));
    }

    #[test]
    fn an_expired_transaction_fails() {
        let s = check_transaction(&fixture(V2), &HashMap::new(), 2_100_000_000).unwrap();
        assert!(error(&s).contains("expired"));
    }

    #[test]
    fn the_balance_must_cover_the_payment_fee_and_reserve() {
        // 1.5 XLM: 1 XLM of reserve leaves 0.5 for 1 XLM plus the fee.
        let s = sim(SIGNED, vec![(A, account(A, 41, 15 * XLM / 10, &[]))]);
        assert!(error(&s).contains("above its reserve"));
        // Each trustline adds half a lumen of reserve.
        let s = sim(
            SIGNED,
            vec![(
                A,
                account(A, 41, 21 * XLM / 10, &[(&format!("USDC:{B}"), 0)]),
            )],
        );
        assert!(error(&s).contains("above its reserve"));
        let s = sim(SIGNED, vec![(A, account(A, 41, 3 * XLM, &[]))]);
        assert!(s.success, "{s:?}");
    }

    #[test]
    fn a_missing_destination_suggests_create_account() {
        let s = sim(SIGNED, vec![(A, account(A, 41, 100 * XLM, &[])), (C, None)]);
        assert!(error(&s).contains("create-account"), "{s:?}");
    }

    #[test]
    fn an_issued_payment_needs_the_asset_and_a_trustline() {
        let usdc = format!("USDC:{B}");
        let s = sim(
            MEMO_ID,
            vec![
                (A, account(A, 41, 100 * XLM, &[])),
                (C, account(C, 1, 100 * XLM, &[])),
            ],
        );
        let e = error(&s);
        assert!(e.contains("doesn't hold USDC"), "{e}");
        assert!(e.contains("no trustline to USDC"), "{e}");
        let s = sim(
            MEMO_ID,
            vec![
                (A, account(A, 41, 100 * XLM, &[(&usdc, XLM / 2)])),
                (C, account(C, 1, 100 * XLM, &[(&usdc, 0)])),
            ],
        );
        assert!(error(&s).contains("has 0.5 USDC"));
        let s = sim(
            MEMO_ID,
            vec![
                (A, account(A, 41, 100 * XLM, &[(&usdc, XLM)])),
                (C, account(C, 1, 100 * XLM, &[(&usdc, 0)])),
            ],
        );
        assert!(s.success, "{s:?}");
    }

    #[test]
    fn creating_an_existing_account_fails() {
        let payload = built(
            vec![Operation::CreateAccount {
                destination: C.into(),
                starting_balance: 2 * XLM,
            }],
            None,
        );
        let list = |c| accounts(vec![(A, account(A, 41, 100 * XLM, &[])), (C, c)]);
        let s = check_transaction(&payload, &list(account(C, 1, XLM, &[])), NOW).unwrap();
        assert!(error(&s).contains("already exists"));
        let s = check_transaction(&payload, &list(None), NOW).unwrap();
        assert!(s.success, "{s:?}");
    }

    #[test]
    fn a_payment_to_an_account_made_earlier_in_the_transaction_passes() {
        let payload = built(
            vec![
                Operation::CreateAccount {
                    destination: C.into(),
                    starting_balance: 2 * XLM,
                },
                Operation::Payment {
                    destination: C.into(),
                    asset: StellarAsset::Native,
                    amount: XLM,
                },
            ],
            None,
        );
        let list = accounts(vec![(A, account(A, 41, 100 * XLM, &[])), (C, None)]);
        let s = check_transaction(&payload, &list, NOW).unwrap();
        assert!(s.success, "{s:?}");
    }

    #[test]
    fn a_merge_needs_no_spare_balance() {
        let s = sim(
            MERGE,
            vec![(A, account(A, 41, XLM, &[])), (C, account(C, 1, XLM, &[]))],
        );
        assert!(s.success, "{s:?}");
        let s = sim(MERGE, vec![(A, account(A, 41, XLM, &[])), (C, None)]);
        assert!(error(&s).contains("nothing can merge"));
    }

    #[test]
    fn a_fee_bump_charges_the_fee_payer() {
        // A has exactly its reserve plus the payment: B pays the fee.
        let s = sim(
            FEE_BUMP,
            vec![
                (A, account(A, 41, 2 * XLM, &[])),
                (B, account(B, 1, 100 * XLM, &[])),
            ],
        );
        assert!(s.success, "{s:?}");
        assert_eq!(s.fee, Some(Amount::native(400, 7, "XLM")));
        let s = sim(FEE_BUMP, vec![(B, None)]);
        assert!(error(&s).contains("doesn't exist"));
    }

    #[test]
    fn lists_the_accounts_to_load() {
        let tx = decode_envelope(&BASE64.decode(OWN_SOURCE).unwrap()).unwrap();
        assert_eq!(touched(&tx), vec![A.to_owned(), C.to_owned(), B.to_owned()]);
    }

    #[test]
    fn soroban_calls_are_not_simulated() {
        let s = sim(INVOKE, vec![(A, account(A, 41, 100 * XLM, &[]))]);
        assert!(s.success);
        assert_eq!(
            s.logs,
            vec!["Soroban operations weren't simulated".to_owned()]
        );
    }
}
