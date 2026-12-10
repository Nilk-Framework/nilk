//! What a Solana transaction does, for the confirmation sheet (#70), and
//! a dry run of it with `simulateTransaction` (#72).
//!
//! [`summarize`] decodes the transaction offline: System transfers,
//! Token and Token-2022 transfers, approvals and authority changes,
//! associated token accounts, compute budget (for the fee) and memos.
//! Other programs are listed as calls. Accounts a v0 message loads from a
//! lookup table are shown as "lookup table <key> index n", since the
//! table isn't fetched.
//!
//! [`simulate`] asks the node whether it would succeed; attach the result
//! with [`TxSummary::simulated`].

use nilk_web3::{Amount, ChainId, Simulation, TransactionPayload, TxAction, TxSummary, Web3Error};
use serde_json::Value;

use crate::client::SolanaClient;
use crate::message::{
    CompiledInstruction, Message, MessageAccount, Transaction, unsigned_transaction,
};
use crate::pubkey::{Pubkey, programs};

/// Lamports each signature costs.
const FEE_PER_SIGNATURE: u64 = 5_000;
/// Compute units an instruction gets when the transaction sets no limit.
const DEFAULT_UNITS_PER_INSTRUCTION: u64 = 200_000;
/// The most compute units a transaction can use.
const MAX_UNITS: u64 = 1_400_000;

/// What the transaction in `payload` does, on `chain` (a `solana` chain).
///
/// `payload` is [`TransactionPayload::Bytes`]: a serialized transaction,
/// legacy or v0, signed or not, or a bare message. Token amounts of
/// unchecked instructions (`Transfer`, `Approve`) have no decimals or
/// symbol; see [`summarize_with`].
pub fn summarize(chain: &ChainId, payload: &TransactionPayload) -> Result<TxSummary, Web3Error> {
    summarize_with(chain, payload, &|_| None)
}

/// Like [`summarize`], with `tokens` giving the decimals and symbol of a
/// token: it is asked about the mint for checked instructions, and about
/// the source token account for unchecked ones (which don't name the
/// mint). Decimals in a checked instruction win over those it gives.
pub fn summarize_with(
    chain: &ChainId,
    payload: &TransactionPayload,
    tokens: &dyn Fn(&Pubkey) -> Option<(u8, String)>,
) -> Result<TxSummary, Web3Error> {
    if chain.namespace() != "solana" {
        return Err(Web3Error::UnsupportedChain(chain.clone()));
    }
    let message = message_of(payload)?;
    let payer = *message
        .fee_payer()
        .ok_or_else(|| Web3Error::InvalidRequest("a Solana message without keys".into()))?;
    let mut decoder = Decoder {
        message: &message,
        payer,
        tokens,
        unit_limit: None,
        unit_price: None,
        budget_instructions: 0,
        memos: Vec::new(),
    };
    let mut summary = TxSummary::new(chain.clone());
    summary.from = Some(payer.to_string());
    for ix in &message.instructions {
        if let Some(action) = decoder.instruction(ix)? {
            summary.actions.push(action);
        }
    }
    summary.fee = Some(sol(decoder.fee()));
    if !decoder.memos.is_empty() {
        summary.memo = Some(decoder.memos.join("\n"));
    }
    Ok(summary)
}

/// Runs the transaction in `payload` on `client`'s node without sending
/// it: signatures aren't checked and the blockhash is replaced, so an
/// unsigned transaction works. A bare message is wrapped in an unsigned
/// transaction first.
pub async fn simulate(
    client: &SolanaClient,
    payload: &TransactionPayload,
) -> Result<Simulation, Web3Error> {
    let bytes = transaction_bytes(payload)?;
    let reply = client.simulate_transaction(&bytes).await?;
    parse_simulation(&reply)
}

/// A [`Simulation`] from a `simulateTransaction` reply: its `value`
/// object, or the whole result with `context` and `value`.
pub fn parse_simulation(reply: &Value) -> Result<Simulation, Web3Error> {
    let value = match reply.get("value") {
        Some(value) if reply.get("context").is_some() => value,
        _ => reply,
    };
    if !value.is_object() {
        return Err(Web3Error::Network(format!(
            "bad simulateTransaction reply: {reply}"
        )));
    }
    let logs: Vec<String> = value["logs"]
        .as_array()
        .map(|logs| {
            logs.iter()
                .filter_map(|l| l.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let units = value["unitsConsumed"].as_u64();
    let mut simulation = match value.get("err").filter(|e| !e.is_null()) {
        Some(err) => {
            let mut reason = describe_error(err);
            if let Some(line) = failing_log(&logs)
                && !reason.contains(line)
            {
                reason = format!("{reason} ({line})");
            }
            let mut s = Simulation::failure(reason);
            s.units = units;
            s
        }
        None => Simulation::success(units),
    };
    simulation.fee = value["fee"].as_u64().map(sol);
    simulation.logs = logs;
    Ok(simulation)
}

/// A transaction error from the node, in one line:
/// `{"InstructionError":[1,{"Custom":1}]}` is
/// "instruction 1: custom program error 0x1".
fn describe_error(err: &Value) -> String {
    match err {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(describe_error)
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(map) if map.len() == 1 => {
            let (kind, inner) = map.iter().next().expect("one entry");
            match (kind.as_str(), inner) {
                ("InstructionError", Value::Array(a)) if a.len() == 2 => {
                    format!("instruction {}: {}", a[0], describe_error(&a[1]))
                }
                ("Custom", Value::Number(n)) => match n.as_u64() {
                    Some(n) => format!("custom program error 0x{n:x}"),
                    None => format!("custom program error {n}"),
                },
                (_, Value::Null) => kind.clone(),
                // A field, such as `{"account_index": 0}`.
                (_, Value::Number(_) | Value::Bool(_)) => {
                    format!("{kind} {}", describe_error(inner))
                }
                _ => format!("{kind}: {}", describe_error(inner)),
            }
        }
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| format!("{k} {}", describe_error(v)))
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

/// The log line that best says why it failed: the last program log
/// mentioning an error, else the last "failed" line.
fn failing_log(logs: &[String]) -> Option<&str> {
    logs.iter()
        .rev()
        .filter_map(|l| l.strip_prefix("Program log: "))
        .find(|l| l.to_ascii_lowercase().contains("error"))
        .or_else(|| {
            logs.iter()
                .rev()
                .find(|l| l.contains(" failed: "))
                .map(String::as_str)
        })
}

/// The message in `payload`: a transaction's, or a bare one.
fn message_of(payload: &TransactionPayload) -> Result<Message, Web3Error> {
    let TransactionPayload::Bytes(bytes) = payload else {
        return Err(Web3Error::InvalidRequest(
            "a Solana transaction is bytes, not JSON".into(),
        ));
    };
    match Transaction::decode(bytes) {
        Ok(tx) => Ok(tx.message),
        Err(e) => Message::decode(bytes).map_err(|_| e),
    }
}

/// `payload` as transaction bytes, a bare message wrapped unsigned.
fn transaction_bytes(payload: &TransactionPayload) -> Result<Vec<u8>, Web3Error> {
    let TransactionPayload::Bytes(bytes) = payload else {
        return Err(Web3Error::InvalidRequest(
            "a Solana transaction is bytes, not JSON".into(),
        ));
    };
    match Transaction::decode(bytes) {
        Ok(_) => Ok(bytes.clone()),
        Err(e) => match Message::decode(bytes) {
            Ok(_) => Ok(unsigned_transaction(bytes)),
            Err(_) => Err(e),
        },
    }
}

fn sol(lamports: u64) -> Amount {
    Amount::native(lamports, 9, "SOL")
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

fn pubkey_at(data: &[u8], at: usize) -> Option<Pubkey> {
    Some(Pubkey(data.get(at..at + 32)?.try_into().ok()?))
}

/// Walks a message's instructions.
struct Decoder<'a> {
    message: &'a Message,
    payer: Pubkey,
    tokens: &'a dyn Fn(&Pubkey) -> Option<(u8, String)>,
    unit_limit: Option<u64>,
    unit_price: Option<u64>,
    budget_instructions: u64,
    memos: Vec<String>,
}

impl Decoder<'_> {
    /// The action of `ix`; `None` for compute budget and memo
    /// instructions, which go to the fee and memo instead.
    fn instruction(&mut self, ix: &CompiledInstruction) -> Result<Option<TxAction>, Web3Error> {
        let program = *self
            .message
            .account_keys
            .get(ix.program_index as usize)
            .ok_or_else(|| {
                Web3Error::InvalidRequest(format!(
                    "a Solana instruction's program {} isn't a static key",
                    ix.program_index
                ))
            })?;
        let accounts = ix
            .accounts
            .iter()
            .map(|&i| {
                self.message.account(i).ok_or_else(|| {
                    Web3Error::InvalidRequest(format!(
                        "a Solana instruction's account {i} is missing"
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let data = &ix.data;

        if program == programs::compute_budget() {
            self.budget_instructions += 1;
            match data.first() {
                Some(2) => self.unit_limit = u32_at(data, 1).map(u64::from),
                Some(3) => self.unit_price = u64_at(data, 1),
                _ => {}
            }
            return Ok(None);
        }
        if program == programs::memo() || program == programs::memo_v1() {
            self.memos.push(String::from_utf8_lossy(data).into_owned());
            return Ok(None);
        }
        let action = if program == programs::system() {
            self.system(&accounts, data)
        } else if program == programs::token() || program == programs::token_2022() {
            self.token(&accounts, data)
        } else if program == programs::associated_token() {
            associated_token(&accounts, data)
        } else {
            None
        };
        Ok(Some(action.unwrap_or_else(|| TxAction::Call {
            contract: program.to_string(),
            function: data.first().map(|b| format!("0x{b:02x}")),
            value: None,
        })))
    }

    /// The most the transaction costs: the signature fee plus the
    /// priority fee (unit price times unit limit, in micro-lamports).
    fn fee(&self) -> u64 {
        let signatures = self.message.header.num_required_signatures as u64;
        let base = FEE_PER_SIGNATURE * signatures;
        let Some(price) = self.unit_price else {
            return base;
        };
        let instructions = self.message.instructions.len() as u64 - self.budget_instructions;
        let limit = self
            .unit_limit
            .unwrap_or(instructions * DEFAULT_UNITS_PER_INSTRUCTION)
            .min(MAX_UNITS);
        let priority = (price as u128 * limit as u128).div_ceil(1_000_000);
        base.saturating_add(u64::try_from(priority).unwrap_or(u64::MAX))
    }

    /// `account` as `from` of a transfer: `None` when it is the fee payer.
    fn from(&self, account: &MessageAccount) -> Option<String> {
        (*account != MessageAccount::Key(self.payer)).then(|| account.to_string())
    }

    fn system(&self, accounts: &[MessageAccount], data: &[u8]) -> Option<TxAction> {
        let account = |i: usize| accounts.get(i);
        match u32_at(data, 0)? {
            // CreateAccount: lamports, space, owner.
            0 => Some(TxAction::Transfer {
                from: self.from(account(0)?),
                to: account(1)?.to_string(),
                amount: sol(u64_at(data, 4)?),
            }),
            // Assign: hands the account to another program.
            1 => Some(TxAction::AccountChange {
                description: format!(
                    "Gives account {} to program {}",
                    account(0)?,
                    pubkey_at(data, 4)?
                ),
                dangerous: true,
            }),
            // Transfer: lamports.
            2 => Some(TxAction::Transfer {
                from: self.from(account(0)?),
                to: account(1)?.to_string(),
                amount: sol(u64_at(data, 4)?),
            }),
            // CreateAccountWithSeed: base, seed, lamports, space, owner.
            3 => {
                let seed = usize::try_from(u64_at(data, 36)?).ok()?;
                Some(TxAction::Transfer {
                    from: self.from(account(0)?),
                    to: account(1)?.to_string(),
                    amount: sol(u64_at(data, 44usize.checked_add(seed)?)?),
                })
            }
            // TransferWithSeed: lamports, seed, owner; from, base, to.
            11 => Some(TxAction::Transfer {
                from: self.from(account(0)?),
                to: account(2)?.to_string(),
                amount: sol(u64_at(data, 4)?),
            }),
            _ => None,
        }
    }

    /// A token amount: `decimals` from the instruction when it has them,
    /// else from `tokens`, else 0.
    fn token_amount(&self, raw: u64, decimals: Option<u8>, token: &MessageAccount) -> Amount {
        let known = token.pubkey().and_then(|key| (self.tokens)(key));
        let decimals = decimals.or(known.as_ref().map(|k| k.0)).unwrap_or(0);
        let symbol = known.map(|k| k.1).unwrap_or_default();
        Amount::token(raw, decimals, symbol, token.to_string())
    }

    fn token(&self, accounts: &[MessageAccount], data: &[u8]) -> Option<TxAction> {
        let account = |i: usize| accounts.get(i);
        match *data.first()? {
            // Transfer: source, destination, owner.
            3 => Some(TxAction::Transfer {
                from: self.from(account(2)?),
                to: account(1)?.to_string(),
                amount: self.token_amount(u64_at(data, 1)?, None, account(0)?),
            }),
            // Approve: source, delegate, owner.
            4 => {
                let raw = u64_at(data, 1)?;
                let token = account(0)?;
                Some(TxAction::Approve {
                    token: token.to_string(),
                    spender: account(1)?.to_string(),
                    amount: (raw != u64::MAX).then(|| self.token_amount(raw, None, token)),
                })
            }
            // Revoke: source, owner.
            5 => Some(TxAction::Other {
                description: format!("Removes the delegate of token account {}", account(0)?),
            }),
            // SetAuthority: authority type, then an optional new key.
            6 => {
                let kind = *data.get(1)?;
                let target = account(0)?;
                let description = match data.get(2)? {
                    1 => format!(
                        "Sets the {} authority of {target} to {}",
                        authority_name(kind),
                        pubkey_at(data, 3)?
                    ),
                    _ => format!("Removes the {} authority of {target}", authority_name(kind)),
                };
                Some(TxAction::AccountChange {
                    description,
                    dangerous: matches!(kind, 2 | 3),
                })
            }
            // Burn: account, mint, owner.
            8 => Some(TxAction::Other {
                description: format!(
                    "Burns {} from token account {}",
                    self.token_amount(u64_at(data, 1)?, None, account(1)?),
                    account(0)?
                ),
            }),
            // CloseAccount: account, destination, owner.
            9 => Some(TxAction::Other {
                description: format!(
                    "Closes token account {}; its SOL goes to {}",
                    account(0)?,
                    account(1)?
                ),
            }),
            // TransferChecked: source, mint, destination, owner.
            12 => Some(TxAction::Transfer {
                from: self.from(account(3)?),
                to: account(2)?.to_string(),
                amount: self.token_amount(u64_at(data, 1)?, Some(*data.get(9)?), account(1)?),
            }),
            // ApproveChecked: source, mint, delegate, owner.
            13 => {
                let raw = u64_at(data, 1)?;
                let decimals = *data.get(9)?;
                let mint = account(1)?;
                Some(TxAction::Approve {
                    token: mint.to_string(),
                    spender: account(2)?.to_string(),
                    amount: (raw != u64::MAX).then(|| self.token_amount(raw, Some(decimals), mint)),
                })
            }
            // BurnChecked: account, mint, owner.
            15 => Some(TxAction::Other {
                description: format!(
                    "Burns {} from token account {}",
                    self.token_amount(u64_at(data, 1)?, Some(*data.get(9)?), account(1)?),
                    account(0)?
                ),
            }),
            // SyncNative: account.
            17 => Some(TxAction::Other {
                description: format!("Updates the wrapped SOL balance of {}", account(0)?),
            }),
            _ => None,
        }
    }
}

/// An associated token account instruction: payer, account, owner, mint,
/// system program, token program.
fn associated_token(accounts: &[MessageAccount], data: &[u8]) -> Option<TxAction> {
    let account = |i: usize| accounts.get(i);
    let create = |verb: &str| -> Option<TxAction> {
        Some(TxAction::Other {
            description: format!(
                "{verb} token account {} for {} (mint {})",
                account(1)?,
                account(2)?,
                account(3)?
            ),
        })
    };
    match data.first() {
        None | Some(0) => create("Creates"),
        Some(1) => create("Creates, if missing,"),
        Some(2) => Some(TxAction::Other {
            description: format!("Recovers tokens from nested token account {}", account(0)?),
        }),
        _ => None,
    }
}

/// A Token or Token-2022 authority type, in words.
fn authority_name(kind: u8) -> String {
    match kind {
        0 => "mint tokens".into(),
        1 => "freeze account".into(),
        2 => "account owner".into(),
        3 => "close account".into(),
        4 => "transfer fee config".into(),
        5 => "withheld withdraw".into(),
        6 => "close mint".into(),
        7 => "interest rate".into(),
        8 => "permanent delegate".into(),
        10 => "transfer hook".into(),
        12 => "metadata pointer".into(),
        other => format!("type {other}"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::instructions::{create_associated_token_account, transfer, transfer_checked};
    use crate::message::{AccountMeta, Hash, Instruction, LookupTable, compile};
    use nilk_web3::{Checks, WarningKind};

    fn key(n: u8) -> Pubkey {
        Pubkey([n; 32])
    }

    fn payer() -> Pubkey {
        key(1)
    }

    fn payload(instructions: &[Instruction], tables: &[LookupTable]) -> TransactionPayload {
        let message = compile(&payer(), instructions, Hash([3; 32]), tables).unwrap();
        TransactionPayload::Bytes(unsigned_transaction(&message))
    }

    fn summary(instructions: &[Instruction]) -> TxSummary {
        summarize(&ChainId::SOLANA, &payload(instructions, &[])).unwrap()
    }

    fn token_ix(data: Vec<u8>, accounts: Vec<AccountMeta>) -> Instruction {
        Instruction {
            program_id: programs::token(),
            accounts,
            data,
        }
    }

    fn with_u64(tag: u8, n: u64) -> Vec<u8> {
        let mut data = vec![tag];
        data.extend(n.to_le_bytes());
        data
    }

    #[test]
    fn a_sol_transfer() {
        let s = summary(&[transfer(&payer(), &key(2), 1_500_000_000)]);
        assert_eq!(s.from, Some(payer().to_string()));
        assert_eq!(
            s.actions,
            vec![TxAction::Transfer {
                from: None,
                to: key(2).to_string(),
                amount: Amount::native(1_500_000_000u64, 9, "SOL"),
            }]
        );
        assert_eq!(sol(1_500_000_000).to_string(), "1.5 SOL");
        assert_eq!(s.fee, Some(Amount::native(5000u64, 9, "SOL")));
        assert_eq!(s.memo, None);
    }

    #[test]
    fn create_account_and_transfer_with_seed() {
        let mut create = 0u32.to_le_bytes().to_vec();
        create.extend(7u64.to_le_bytes());
        create.extend(165u64.to_le_bytes());
        create.extend(programs::token().0);
        let mut seeded = 11u32.to_le_bytes().to_vec();
        seeded.extend(9u64.to_le_bytes());
        seeded.extend(4u64.to_le_bytes());
        seeded.extend(b"seed");
        seeded.extend(key(8).0);
        let s = summary(&[
            Instruction {
                program_id: programs::system(),
                accounts: vec![
                    AccountMeta::writable(payer(), true),
                    AccountMeta::writable(key(4), true),
                ],
                data: create,
            },
            Instruction {
                program_id: programs::system(),
                accounts: vec![
                    AccountMeta::writable(key(5), false),
                    AccountMeta::readonly(payer(), true),
                    AccountMeta::writable(key(6), false),
                ],
                data: seeded,
            },
        ]);
        assert_eq!(
            s.actions,
            vec![
                TxAction::Transfer {
                    from: None,
                    to: key(4).to_string(),
                    amount: sol(7),
                },
                TxAction::Transfer {
                    from: Some(key(5).to_string()),
                    to: key(6).to_string(),
                    amount: sol(9),
                },
            ]
        );
        // Two signers.
        assert_eq!(s.fee, Some(sol(10_000)));
    }

    #[test]
    fn an_spl_transfer_without_decimals() {
        let ix = token_ix(
            with_u64(3, 250),
            vec![
                AccountMeta::writable(key(2), false),
                AccountMeta::writable(key(3), false),
                AccountMeta::readonly(payer(), true),
            ],
        );
        let s = summary(std::slice::from_ref(&ix));
        assert_eq!(
            s.actions,
            vec![TxAction::Transfer {
                from: None,
                to: key(3).to_string(),
                amount: Amount::token(250u64, 0, "", key(2).to_string()),
            }]
        );

        // An app that knows the token account's mint.
        let known = |k: &Pubkey| (*k == key(2)).then(|| (2, "USDX".to_owned()));
        let s = summarize_with(&ChainId::SOLANA, &payload(&[ix], &[]), &known).unwrap();
        let TxAction::Transfer { amount, .. } = &s.actions[0] else {
            panic!("a transfer")
        };
        assert_eq!(amount.to_string(), "2.5 USDX");
    }

    #[test]
    fn a_token_2022_transfer_checked_from_another_owner() {
        let ix = transfer_checked(
            &programs::token_2022(),
            &key(2),
            &key(9),
            &key(3),
            &key(4),
            1_000_000,
            6,
        );
        let s = summary(&[ix]);
        assert_eq!(
            s.actions,
            vec![TxAction::Transfer {
                from: Some(key(4).to_string()),
                to: key(3).to_string(),
                amount: Amount::token(1_000_000u64, 6, "", key(9).to_string()),
            }]
        );
    }

    #[test]
    fn an_unlimited_approval_is_flagged() {
        let ix = token_ix(
            with_u64(4, u64::MAX),
            vec![
                AccountMeta::writable(key(2), false),
                AccountMeta::readonly(key(5), false),
                AccountMeta::readonly(payer(), true),
            ],
        );
        let s = summary(&[ix]);
        assert_eq!(
            s.actions,
            vec![TxAction::Approve {
                token: key(2).to_string(),
                spender: key(5).to_string(),
                amount: None,
            }]
        );
        let s = s.check(&Checks::default());
        assert_eq!(s.warnings[0].kind, WarningKind::UnlimitedApproval);
    }

    #[test]
    fn a_limited_approve_checked() {
        let mut data = with_u64(13, 500);
        data.push(2);
        let ix = token_ix(
            data,
            vec![
                AccountMeta::writable(key(2), false),
                AccountMeta::readonly(key(9), false),
                AccountMeta::readonly(key(5), false),
                AccountMeta::readonly(payer(), true),
            ],
        );
        let s = summary(&[ix]);
        assert_eq!(
            s.actions,
            vec![TxAction::Approve {
                token: key(9).to_string(),
                spender: key(5).to_string(),
                amount: Some(Amount::token(500u64, 2, "", key(9).to_string())),
            }]
        );
        assert!(s.check(&Checks::default()).warnings.is_empty());
    }

    #[test]
    fn revoke_and_close_account() {
        let s = summary(&[
            token_ix(
                vec![5],
                vec![
                    AccountMeta::writable(key(2), false),
                    AccountMeta::readonly(payer(), true),
                ],
            ),
            token_ix(
                vec![9],
                vec![
                    AccountMeta::writable(key(2), false),
                    AccountMeta::writable(key(6), false),
                    AccountMeta::readonly(payer(), true),
                ],
            ),
        ]);
        assert_eq!(
            s.actions,
            vec![
                TxAction::Other {
                    description: format!("Removes the delegate of token account {}", key(2)),
                },
                TxAction::Other {
                    description: format!(
                        "Closes token account {}; its SOL goes to {}",
                        key(2),
                        key(6)
                    ),
                },
            ]
        );
    }

    #[test]
    fn set_authority_of_the_owner_is_dangerous() {
        let accounts = vec![
            AccountMeta::writable(key(2), false),
            AccountMeta::readonly(payer(), true),
        ];
        let mut owner = vec![6, 2, 1];
        owner.extend(key(7).0);
        let s = summary(&[
            token_ix(owner, accounts.clone()),
            token_ix(vec![6, 0, 0], accounts),
        ]);
        assert_eq!(
            s.actions,
            vec![
                TxAction::AccountChange {
                    description: format!(
                        "Sets the account owner authority of {} to {}",
                        key(2),
                        key(7)
                    ),
                    dangerous: true,
                },
                TxAction::AccountChange {
                    description: format!("Removes the mint tokens authority of {}", key(2)),
                    dangerous: false,
                },
            ]
        );
        let s = s.check(&Checks::default());
        assert_eq!(s.warnings.len(), 1);
        assert_eq!(s.warnings[0].kind, WarningKind::AccountTakeover);
    }

    #[test]
    fn creating_an_associated_token_account() {
        let ix = create_associated_token_account(
            &payer(),
            &key(3),
            &key(4),
            &key(9),
            &programs::token(),
        );
        let s = summary(&[ix]);
        assert_eq!(
            s.actions,
            vec![TxAction::Other {
                description: format!(
                    "Creates, if missing, token account {} for {} (mint {})",
                    key(3),
                    key(4),
                    key(9)
                ),
            }]
        );
    }

    #[test]
    fn compute_budget_sets_the_fee_and_memos_are_kept() {
        let mut limit = vec![2];
        limit.extend(300_000u32.to_le_bytes());
        let s = summary(&[
            Instruction {
                program_id: programs::compute_budget(),
                accounts: vec![],
                data: limit,
            },
            Instruction {
                program_id: programs::compute_budget(),
                accounts: vec![],
                data: with_u64(3, 10_000),
            },
            Instruction {
                program_id: programs::memo(),
                accounts: vec![AccountMeta::readonly(payer(), true)],
                data: b"order 42".to_vec(),
            },
            transfer(&payer(), &key(2), 1),
        ]);
        // Only the transfer is an action.
        assert_eq!(s.actions.len(), 1);
        assert_eq!(s.memo.as_deref(), Some("order 42"));
        // 5000 + 300_000 units * 10_000 micro-lamports.
        assert_eq!(s.fee, Some(sol(8_000)));

        // Without a limit: 200_000 units for the one other instruction.
        let s = summary(&[
            Instruction {
                program_id: programs::compute_budget(),
                accounts: vec![],
                data: with_u64(3, 1_000_001),
            },
            transfer(&payer(), &key(2), 1),
        ]);
        assert_eq!(s.fee, Some(sol(5_000 + 200_001)));
    }

    #[test]
    fn unknown_programs_are_calls() {
        let s = summary(&[Instruction {
            program_id: key(8),
            accounts: vec![AccountMeta::writable(payer(), true)],
            data: vec![7, 1, 2],
        }]);
        assert_eq!(
            s.actions,
            vec![TxAction::Call {
                contract: key(8).to_string(),
                function: Some("0x07".into()),
                value: None,
            }]
        );
    }

    #[test]
    fn a_v0_transfer_to_a_lookup_table_account() {
        let table = LookupTable {
            key: key(7),
            addresses: vec![key(5), key(2)],
        };
        let p = payload(&[transfer(&payer(), &key(2), 5)], &[table]);
        let s = summarize(&ChainId::SOLANA_DEVNET, &p).unwrap();
        assert_eq!(
            s.actions,
            vec![TxAction::Transfer {
                from: None,
                to: format!("lookup table {} index 1", key(7)),
                amount: sol(5),
            }]
        );
    }

    #[test]
    fn a_bare_message_is_accepted() {
        let message = compile(
            &payer(),
            &[transfer(&payer(), &key(2), 5)],
            Hash([3; 32]),
            &[],
        )
        .unwrap();
        let s = summarize(
            &ChainId::SOLANA,
            &TransactionPayload::Bytes(message.clone()),
        )
        .unwrap();
        assert_eq!(s.actions.len(), 1);
        assert_eq!(
            transaction_bytes(&TransactionPayload::Bytes(message.clone())).unwrap(),
            unsigned_transaction(&message)
        );
    }

    #[test]
    fn rejects_what_it_cant_read() {
        let p = payload(&[transfer(&payer(), &key(2), 5)], &[]);
        assert!(matches!(
            summarize(&ChainId::ETHEREUM, &p),
            Err(Web3Error::UnsupportedChain(_))
        ));
        assert!(summarize(&ChainId::SOLANA, &TransactionPayload::Json(json!({}))).is_err());
        assert!(summarize(&ChainId::SOLANA, &TransactionPayload::Bytes(vec![1, 2, 3])).is_err());
    }

    #[test]
    fn parses_a_successful_simulation() {
        let reply = json!({
            "context": { "slot": 1 },
            "value": {
                "err": null,
                "logs": ["Program 11111111111111111111111111111111 invoke [1]",
                         "Program 11111111111111111111111111111111 success"],
                "unitsConsumed": 150,
                "accounts": null,
            }
        });
        let s = parse_simulation(&reply).unwrap();
        assert!(s.success);
        assert_eq!(s.units, Some(150));
        assert_eq!(s.logs.len(), 2);
        assert_eq!(s.error, None);
    }

    #[test]
    fn parses_a_failed_simulation() {
        let value = json!({
            "err": { "InstructionError": [1, { "Custom": 1 }] },
            "logs": [
                "Program TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA invoke [1]",
                "Program log: Instruction: TransferChecked",
                "Program log: Error: insufficient funds",
                "Program TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA failed: custom program error: 0x1",
            ],
            "unitsConsumed": 4000,
        });
        let s = parse_simulation(&value).unwrap();
        assert!(!s.success);
        assert_eq!(s.units, Some(4000));
        assert_eq!(
            s.error.as_deref(),
            Some("instruction 1: custom program error 0x1 (Error: insufficient funds)")
        );

        let s = parse_simulation(&json!({
            "err": { "InstructionError": [0, "InsufficientFunds"] },
            "logs": [],
        }))
        .unwrap();
        assert_eq!(s.error.as_deref(), Some("instruction 0: InsufficientFunds"));

        let s = parse_simulation(&json!({ "err": "AccountNotFound", "logs": null })).unwrap();
        assert_eq!(s.error.as_deref(), Some("AccountNotFound"));

        let s = parse_simulation(
            &json!({ "err": { "InsufficientFundsForRent": { "account_index": 0 } } }),
        )
        .unwrap();
        assert_eq!(
            s.error.as_deref(),
            Some("InsufficientFundsForRent: account_index 0")
        );

        assert!(parse_simulation(&json!(null)).is_err());
    }
}
