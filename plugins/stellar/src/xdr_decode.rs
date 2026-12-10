//! Reads a `TransactionEnvelope` back (#71): the parts the confirmation
//! sheet and the Horizon checks need.
//!
//! Every classic operation is read, so the ones after it are too; a
//! Soroban `invoke_host_function` is read up to the contract and the
//! function's name, which is all a summary shows (a Soroban transaction
//! has one operation, so nothing after it is lost).

use nilk_web3::Web3Error;
use nilk_web3::address::stellar::{self, StellarAccount};

use crate::xdr::StellarAsset;

/// A decoded transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedTx {
    /// `G…` or `M…`.
    pub source: String,
    /// The most it pays in fees, in stroops: the outer fee of a fee bump.
    pub fee: i64,
    /// Who pays the fee, when a fee bump names someone.
    pub fee_source: Option<String>,
    pub sequence: i64,
    /// Valid between these times, seconds since the Unix epoch; 0 for no
    /// bound.
    pub time_bounds: Option<(u64, u64)>,
    /// The lowest account sequence it accepts, from v2 preconditions.
    pub min_sequence: Option<i64>,
    pub memo: Memo,
    pub operations: Vec<DecodedOp>,
}

/// A transaction's memo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Memo {
    None,
    /// Up to 28 bytes, usually text.
    Text(Vec<u8>),
    Id(u64),
    Hash([u8; 32]),
    Return([u8; 32]),
}

/// One operation and the account it acts for, if not the transaction's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedOp {
    pub source: Option<String>,
    pub body: OpBody,
}

/// What a trustline is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrustAsset {
    Asset(StellarAsset),
    /// Shares of the constant-product pool of two assets.
    PoolShare(StellarAsset, StellarAsset),
}

/// A signer key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SignerKey {
    /// A `G…` account key.
    Ed25519(String),
    PreAuthTx([u8; 32]),
    HashX([u8; 32]),
    /// A `G…` key signing a payload.
    SignedPayload(String),
}

/// The fields a set-options operation sets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SetOptions {
    pub inflation_dest: Option<String>,
    pub clear_flags: Option<u32>,
    pub set_flags: Option<u32>,
    pub master_weight: Option<u32>,
    pub low_threshold: Option<u32>,
    pub med_threshold: Option<u32>,
    pub high_threshold: Option<u32>,
    pub home_domain: Option<String>,
    pub signer: Option<(SignerKey, u32)>,
}

/// An operation's body: the ones a summary shows in detail, and the
/// others by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OpBody {
    CreateAccount {
        destination: String,
        starting_balance: i64,
    },
    Payment {
        destination: String,
        asset: StellarAsset,
        amount: i64,
    },
    PathPaymentStrictReceive {
        send_asset: StellarAsset,
        send_max: i64,
        destination: String,
        dest_asset: StellarAsset,
        dest_amount: i64,
    },
    PathPaymentStrictSend {
        send_asset: StellarAsset,
        send_amount: i64,
        destination: String,
        dest_asset: StellarAsset,
        dest_min: i64,
    },
    ChangeTrust {
        asset: TrustAsset,
        limit: i64,
    },
    SetOptions(SetOptions),
    AccountMerge {
        destination: String,
    },
    /// `invoke_host_function` calling `function` on `contract` (`C…` or
    /// `G…`).
    InvokeContract {
        contract: String,
        function: String,
    },
    /// Any other operation, described.
    Other(String),
}

/// Seconds since the Unix epoch, from and to; 0 for no bound.
type TimeBounds = (u64, u64);

const ENVELOPE_TYPE_TX_V0: u32 = 0;
const ENVELOPE_TYPE_TX: u32 = 2;
const ENVELOPE_TYPE_TX_FEE_BUMP: u32 = 5;

/// Decodes a `TransactionEnvelope` (v0, v1 or fee bump).
pub(crate) fn decode_envelope(bytes: &[u8]) -> Result<DecodedTx, Web3Error> {
    let mut r = Reader::new(bytes);
    let tx = match r.u32()? {
        ENVELOPE_TYPE_TX_V0 => r.transaction_v0()?,
        ENVELOPE_TYPE_TX => r.transaction()?,
        ENVELOPE_TYPE_TX_FEE_BUMP => {
            let fee_source = r.muxed_account()?;
            let fee = r.i64()?;
            if r.u32()? != ENVELOPE_TYPE_TX {
                return Err(bad("a fee bump must wrap a v1 transaction"));
            }
            let mut inner = r.transaction()?;
            if inner.complete {
                r.signatures()?;
                r.void_ext()?;
            }
            inner.tx.fee = fee;
            inner.tx.fee_source = Some(fee_source);
            inner
        }
        other => return Err(bad(format!("unknown envelope type {other}"))),
    };
    if tx.complete {
        r.signatures()?;
        if !r.is_empty() {
            return Err(bad("bytes left after the envelope"));
        }
    }
    Ok(tx.tx)
}

fn bad(message: impl std::fmt::Display) -> Web3Error {
    Web3Error::InvalidRequest(format!("not a Stellar transaction: {message}"))
}

/// A transaction, and whether all of it was read (an
/// `invoke_host_function` stops the reading).
struct Read {
    tx: DecodedTx,
    complete: bool,
}

/// XDR, read: big-endian, padded to 4 bytes.
struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes }
    }

    fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Web3Error> {
        if self.bytes.len() < n {
            return Err(bad("it ends too early"));
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(head)
    }

    fn u32(&mut self) -> Result<u32, Web3Error> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().expect("4")))
    }

    fn i32(&mut self) -> Result<i32, Web3Error> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().expect("4")))
    }

    fn u64(&mut self) -> Result<u64, Web3Error> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().expect("8")))
    }

    fn i64(&mut self) -> Result<i64, Web3Error> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().expect("8")))
    }

    fn bool(&mut self) -> Result<bool, Web3Error> {
        match self.u32()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(bad(format!("{other} is not a boolean"))),
        }
    }

    fn hash(&mut self) -> Result<[u8; 32], Web3Error> {
        Ok(self.take(32)?.try_into().expect("32"))
    }

    /// `opaque<max>`.
    fn var_opaque(&mut self, max: usize) -> Result<&'a [u8], Web3Error> {
        let len = self.u32()? as usize;
        if len > max {
            return Err(bad(format!("{len} bytes where at most {max} fit")));
        }
        let data = self.take(len)?;
        let padding = self.take((4 - len % 4) % 4)?;
        if padding.iter().any(|&b| b != 0) {
            return Err(bad("non-zero padding"));
        }
        Ok(data)
    }

    fn string(&mut self, max: usize) -> Result<String, Web3Error> {
        Ok(String::from_utf8_lossy(self.var_opaque(max)?).into_owned())
    }

    /// The length of an array of at most `max` items.
    fn len(&mut self, max: u32) -> Result<usize, Web3Error> {
        let len = self.u32()?;
        if len > max {
            return Err(bad(format!("{len} items where at most {max} fit")));
        }
        Ok(len as usize)
    }

    fn void_ext(&mut self) -> Result<(), Web3Error> {
        match self.u32()? {
            0 => Ok(()),
            other => Err(bad(format!("unknown extension {other}"))),
        }
    }

    /// `AccountID`, as `G…`.
    fn account_id(&mut self) -> Result<String, Web3Error> {
        match self.u32()? {
            0 => Ok(g(self.hash()?)),
            other => Err(bad(format!("unknown public key type {other}"))),
        }
    }

    /// `MuxedAccount`, as `G…` or `M…`.
    fn muxed_account(&mut self) -> Result<String, Web3Error> {
        match self.u32()? {
            0 => Ok(g(self.hash()?)),
            0x100 => {
                let id = self.u64()?;
                let key = self.hash()?;
                Ok(stellar::encode(&StellarAccount::Muxed { key, id }))
            }
            other => Err(bad(format!("unknown account type {other}"))),
        }
    }

    fn asset_code(&mut self, width: usize) -> Result<String, Web3Error> {
        let raw = self.take(width)?;
        let end = raw.iter().position(|&b| b == 0).unwrap_or(width);
        Ok(String::from_utf8_lossy(&raw[..end]).into_owned())
    }

    fn asset(&mut self) -> Result<StellarAsset, Web3Error> {
        let width = match self.u32()? {
            0 => return Ok(StellarAsset::Native),
            1 => 4,
            2 => 12,
            other => return Err(bad(format!("unknown asset type {other}"))),
        };
        let code = self.asset_code(width)?;
        let issuer = self.account_id()?;
        Ok(StellarAsset::Issued { code, issuer })
    }

    fn assets(&mut self, max: u32) -> Result<(), Web3Error> {
        for _ in 0..self.len(max)? {
            self.asset()?;
        }
        Ok(())
    }

    fn price(&mut self) -> Result<(i32, i32), Web3Error> {
        Ok((self.i32()?, self.i32()?))
    }

    fn signer_key(&mut self) -> Result<SignerKey, Web3Error> {
        Ok(match self.u32()? {
            0 => SignerKey::Ed25519(g(self.hash()?)),
            1 => SignerKey::PreAuthTx(self.hash()?),
            2 => SignerKey::HashX(self.hash()?),
            3 => {
                let key = g(self.hash()?);
                self.var_opaque(64)?;
                SignerKey::SignedPayload(key)
            }
            other => return Err(bad(format!("unknown signer key type {other}"))),
        })
    }

    fn optional<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, Web3Error>,
    ) -> Result<Option<T>, Web3Error> {
        if self.bool()? {
            read(self).map(Some)
        } else {
            Ok(None)
        }
    }

    fn signatures(&mut self) -> Result<(), Web3Error> {
        for _ in 0..self.len(20)? {
            self.take(4)?; // hint
            self.var_opaque(64)?;
        }
        Ok(())
    }

    fn memo(&mut self) -> Result<Memo, Web3Error> {
        Ok(match self.u32()? {
            0 => Memo::None,
            1 => Memo::Text(self.var_opaque(28)?.to_vec()),
            2 => Memo::Id(self.u64()?),
            3 => Memo::Hash(self.hash()?),
            4 => Memo::Return(self.hash()?),
            other => return Err(bad(format!("unknown memo type {other}"))),
        })
    }

    fn time_bounds(&mut self) -> Result<TimeBounds, Web3Error> {
        Ok((self.u64()?, self.u64()?))
    }

    /// `Preconditions`: the time bounds and the lowest sequence.
    fn preconditions(&mut self) -> Result<(Option<TimeBounds>, Option<i64>), Web3Error> {
        match self.u32()? {
            0 => Ok((None, None)),
            1 => Ok((Some(self.time_bounds()?), None)),
            2 => {
                let time = self.optional(Self::time_bounds)?;
                self.optional(|r| Ok((r.u32()?, r.u32()?)))?; // ledger bounds
                let min_sequence = self.optional(Self::i64)?;
                self.u64()?; // min sequence age
                self.u32()?; // min sequence ledger gap
                for _ in 0..self.len(2)? {
                    self.signer_key()?;
                }
                Ok((time, min_sequence))
            }
            other => Err(bad(format!("unknown precondition type {other}"))),
        }
    }

    /// `Transaction` (v1).
    fn transaction(&mut self) -> Result<Read, Web3Error> {
        let source = self.muxed_account()?;
        let fee = self.u32()? as i64;
        let sequence = self.i64()?;
        let (time_bounds, min_sequence) = self.preconditions()?;
        let memo = self.memo()?;
        let (operations, mut complete) = self.operations()?;
        if complete {
            match self.u32()? {
                0 => {}
                // Soroban resources, which aren't read: they end the
                // transaction, so the reading stops here.
                1 => complete = false,
                other => return Err(bad(format!("unknown extension {other}"))),
            }
        }
        Ok(Read {
            tx: DecodedTx {
                source,
                fee,
                fee_source: None,
                sequence,
                time_bounds,
                min_sequence,
                memo,
                operations,
            },
            complete,
        })
    }

    /// `TransactionV0`, from before muxed accounts.
    fn transaction_v0(&mut self) -> Result<Read, Web3Error> {
        let source = g(self.hash()?);
        let fee = self.u32()? as i64;
        let sequence = self.i64()?;
        let time_bounds = self.optional(Self::time_bounds)?;
        let memo = self.memo()?;
        let (operations, complete) = self.operations()?;
        if complete {
            self.void_ext()?;
        }
        Ok(Read {
            tx: DecodedTx {
                source,
                fee,
                fee_source: None,
                sequence,
                time_bounds,
                min_sequence: None,
                memo,
                operations,
            },
            complete,
        })
    }

    /// The operations, and whether the reading got past them.
    fn operations(&mut self) -> Result<(Vec<DecodedOp>, bool), Web3Error> {
        let count = self.len(100)?;
        if count == 0 {
            return Err(bad("no operations"));
        }
        let mut ops = Vec::with_capacity(count);
        for i in 0..count {
            let source = self.optional(Self::muxed_account)?;
            let kind = self.u32()?;
            if kind == 24 {
                // invoke_host_function: read the head of it, then stop.
                ops.push(DecodedOp {
                    source,
                    body: self.host_function()?,
                });
                if i + 1 < count {
                    ops.push(DecodedOp {
                        source: None,
                        body: OpBody::Other(format!(
                            "{} more operations that couldn't be read",
                            count - i - 1
                        )),
                    });
                }
                return Ok((ops, false));
            }
            let body = self.operation(kind)?;
            ops.push(DecodedOp { source, body });
        }
        Ok((ops, true))
    }

    fn host_function(&mut self) -> Result<OpBody, Web3Error> {
        Ok(match self.u32()? {
            0 => {
                let contract = match self.u32()? {
                    0 => self.account_id()?,
                    1 => contract(self.hash()?),
                    _ => return Ok(OpBody::Other("Calls a Soroban contract".into())),
                };
                OpBody::InvokeContract {
                    contract,
                    function: self.string(32)?,
                }
            }
            1 | 3 => OpBody::Other("Deploys a Soroban contract".into()),
            2 => OpBody::Other("Uploads Soroban contract code".into()),
            other => OpBody::Other(format!("Runs Soroban host function {other}")),
        })
    }

    fn operation(&mut self, kind: u32) -> Result<OpBody, Web3Error> {
        Ok(match kind {
            0 => OpBody::CreateAccount {
                destination: self.account_id()?,
                starting_balance: self.i64()?,
            },
            1 => OpBody::Payment {
                destination: self.muxed_account()?,
                asset: self.asset()?,
                amount: self.i64()?,
            },
            2 => {
                let send_asset = self.asset()?;
                let send_max = self.i64()?;
                let destination = self.muxed_account()?;
                let dest_asset = self.asset()?;
                let dest_amount = self.i64()?;
                self.assets(5)?;
                OpBody::PathPaymentStrictReceive {
                    send_asset,
                    send_max,
                    destination,
                    dest_asset,
                    dest_amount,
                }
            }
            3 | 12 => {
                let selling = self.asset()?;
                let buying = self.asset()?;
                let amount = self.i64()?;
                self.price()?;
                let offer = self.i64()?;
                let what = if kind == 3 { "sell" } else { "buy" };
                OpBody::Other(if offer == 0 {
                    format!(
                        "Makes an offer to {what} {} for {} on the exchange",
                        amount_text(if kind == 3 { &selling } else { &buying }, amount),
                        if kind == 3 {
                            asset_name(&buying)
                        } else {
                            asset_name(&selling)
                        }
                    )
                } else if amount == 0 {
                    format!("Cancels exchange offer {offer}")
                } else {
                    format!("Changes exchange offer {offer}")
                })
            }
            4 => {
                let selling = self.asset()?;
                let buying = self.asset()?;
                let amount = self.i64()?;
                self.price()?;
                OpBody::Other(format!(
                    "Makes a passive offer to sell {} for {}",
                    amount_text(&selling, amount),
                    asset_name(&buying)
                ))
            }
            5 => OpBody::SetOptions(SetOptions {
                inflation_dest: self.optional(Self::account_id)?,
                clear_flags: self.optional(Self::u32)?,
                set_flags: self.optional(Self::u32)?,
                master_weight: self.optional(Self::u32)?,
                low_threshold: self.optional(Self::u32)?,
                med_threshold: self.optional(Self::u32)?,
                high_threshold: self.optional(Self::u32)?,
                home_domain: self.optional(|r| r.string(32))?,
                signer: self.optional(|r| Ok((r.signer_key()?, r.u32()?)))?,
            }),
            6 => {
                let asset = match self.u32()? {
                    0 => TrustAsset::Asset(StellarAsset::Native),
                    width @ (1 | 2) => {
                        let code = self.asset_code(if width == 1 { 4 } else { 12 })?;
                        let issuer = self.account_id()?;
                        TrustAsset::Asset(StellarAsset::Issued { code, issuer })
                    }
                    3 => {
                        if self.u32()? != 0 {
                            return Err(bad("unknown liquidity pool type"));
                        }
                        let a = self.asset()?;
                        let b = self.asset()?;
                        self.i32()?; // fee
                        TrustAsset::PoolShare(a, b)
                    }
                    other => return Err(bad(format!("unknown asset type {other}"))),
                };
                OpBody::ChangeTrust {
                    asset,
                    limit: self.i64()?,
                }
            }
            7 => {
                let trustor = self.account_id()?;
                let code = match self.u32()? {
                    1 => self.asset_code(4)?,
                    2 => self.asset_code(12)?,
                    other => return Err(bad(format!("unknown asset type {other}"))),
                };
                let authorize = self.u32()?;
                OpBody::Other(if authorize == 0 {
                    format!("Takes back {trustor}'s permission to hold {code}")
                } else {
                    format!("Lets {trustor} hold {code}")
                })
            }
            8 => OpBody::AccountMerge {
                destination: self.muxed_account()?,
            },
            9 => OpBody::Other("Runs inflation".into()),
            10 => {
                let name = self.string(64)?;
                let value = self.optional(|r| r.var_opaque(64).map(<[u8]>::len))?;
                OpBody::Other(match value {
                    Some(_) => format!("Sets the account's data entry {name:?}"),
                    None => format!("Deletes the account's data entry {name:?}"),
                })
            }
            11 => OpBody::Other(format!(
                "Bumps the account's sequence number to {}",
                self.i64()?
            )),
            13 => {
                let send_asset = self.asset()?;
                let send_amount = self.i64()?;
                let destination = self.muxed_account()?;
                let dest_asset = self.asset()?;
                let dest_min = self.i64()?;
                self.assets(5)?;
                OpBody::PathPaymentStrictSend {
                    send_asset,
                    send_amount,
                    destination,
                    dest_asset,
                    dest_min,
                }
            }
            14 => {
                let asset = self.asset()?;
                let amount = self.i64()?;
                for _ in 0..self.len(10)? {
                    if self.u32()? != 0 {
                        return Err(bad("unknown claimant type"));
                    }
                    self.account_id()?;
                    self.claim_predicate(0)?;
                }
                OpBody::Other(format!(
                    "Locks {} in a claimable balance",
                    amount_text(&asset, amount)
                ))
            }
            15 => {
                self.claimable_balance_id()?;
                OpBody::Other("Claims a claimable balance".into())
            }
            16 => OpBody::Other(format!(
                "Starts paying the reserves of {}",
                self.account_id()?
            )),
            17 => OpBody::Other("Stops paying another account's reserves".into()),
            18 => {
                match self.u32()? {
                    0 => self.ledger_key()?,
                    1 => {
                        self.account_id()?;
                        self.signer_key()?;
                    }
                    other => return Err(bad(format!("unknown sponsorship type {other}"))),
                }
                OpBody::Other("Revokes a reserve sponsorship".into())
            }
            19 => {
                let asset = self.asset()?;
                let from = self.muxed_account()?;
                let amount = self.i64()?;
                OpBody::Other(format!(
                    "Claws back {} from {from}",
                    amount_text(&asset, amount)
                ))
            }
            20 => {
                self.claimable_balance_id()?;
                OpBody::Other("Claws back a claimable balance".into())
            }
            21 => {
                let trustor = self.account_id()?;
                let asset = self.asset()?;
                self.u32()?;
                self.u32()?;
                OpBody::Other(format!(
                    "Changes {trustor}'s trustline flags for {}",
                    asset_name(&asset)
                ))
            }
            22 => {
                self.hash()?;
                self.i64()?;
                self.i64()?;
                self.price()?;
                self.price()?;
                OpBody::Other("Deposits into a liquidity pool".into())
            }
            23 => {
                self.hash()?;
                self.i64()?;
                self.i64()?;
                self.i64()?;
                OpBody::Other("Withdraws from a liquidity pool".into())
            }
            25 => {
                self.void_ext()?;
                self.u32()?;
                OpBody::Other("Extends the lifetime of Soroban contract data".into())
            }
            26 => {
                self.void_ext()?;
                OpBody::Other("Restores archived Soroban contract data".into())
            }
            other => return Err(bad(format!("unknown operation type {other}"))),
        })
    }

    fn claim_predicate(&mut self, depth: u32) -> Result<(), Web3Error> {
        if depth > 4 {
            return Err(bad("a claim predicate nested too deep"));
        }
        match self.u32()? {
            0 => {}
            1 | 2 => {
                for _ in 0..self.len(2)? {
                    self.claim_predicate(depth + 1)?;
                }
            }
            3 => {
                if self.bool()? {
                    self.claim_predicate(depth + 1)?;
                }
            }
            4 | 5 => {
                self.i64()?;
            }
            other => return Err(bad(format!("unknown claim predicate {other}"))),
        }
        Ok(())
    }

    fn claimable_balance_id(&mut self) -> Result<(), Web3Error> {
        match self.u32()? {
            0 => self.hash().map(drop),
            other => Err(bad(format!("unknown claimable balance id type {other}"))),
        }
    }

    /// The classic `LedgerKey`s a sponsorship can be about.
    fn ledger_key(&mut self) -> Result<(), Web3Error> {
        match self.u32()? {
            0 => {
                self.account_id()?;
            }
            1 => {
                self.account_id()?;
                match self.u32()? {
                    0 => {}
                    1 => {
                        self.take(4)?;
                        self.account_id()?;
                    }
                    2 => {
                        self.take(12)?;
                        self.account_id()?;
                    }
                    3 => {
                        self.hash()?;
                    }
                    other => return Err(bad(format!("unknown asset type {other}"))),
                }
            }
            2 => {
                self.account_id()?;
                self.i64()?;
            }
            3 => {
                self.account_id()?;
                self.string(64)?;
            }
            4 => self.claimable_balance_id()?,
            5 => {
                self.hash()?;
            }
            other => return Err(bad(format!("unsupported ledger key type {other}"))),
        }
        Ok(())
    }
}

/// A key as a `G…` address.
fn g(key: [u8; 32]) -> String {
    stellar::encode(&StellarAccount::Account(key))
}

/// A contract id as a `C…` address (SEP-23).
pub(crate) fn contract(id: [u8; 32]) -> String {
    const CONTRACT: u8 = 2 << 3;
    const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut raw = Vec::with_capacity(35);
    raw.push(CONTRACT);
    raw.extend_from_slice(&id);
    let mut crc: u16 = 0;
    for &byte in &raw {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    raw.extend_from_slice(&crc.to_le_bytes());
    let mut out = String::with_capacity(56);
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for &byte in &raw {
        buffer = (buffer << 8) | byte as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(BASE32[((buffer >> bits) & 31) as usize] as char);
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(BASE32[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// `XLM`, or an issued asset's code.
pub(crate) fn asset_name(asset: &StellarAsset) -> &str {
    match asset {
        StellarAsset::Native => "XLM",
        StellarAsset::Issued { code, .. } => code,
    }
}

/// `amount` stroops of `asset`, as `1.5 USDC`.
pub(crate) fn amount_text(asset: &StellarAsset, amount: i64) -> String {
    format!("{} {}", crate::format_amount(amount), asset_name(asset))
}

/// The `G…` address of a `G…` or `M…` address.
pub(crate) fn base_account(address: &str) -> String {
    match stellar::decode(address) {
        Ok(StellarAccount::Muxed { key, .. }) => g(key),
        _ => address.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contract_addresses_are_strkeys() {
        let c = contract([0; 32]);
        assert_eq!(c.len(), 56);
        assert!(c.starts_with('C'));
        assert_eq!(
            c,
            "CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4"
        );
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_envelope(&[]).is_err());
        assert!(decode_envelope(&[0, 0, 0, 9]).is_err());
        assert!(decode_envelope(&[0, 0, 0, 2, 0, 0, 0]).is_err());
    }
}
