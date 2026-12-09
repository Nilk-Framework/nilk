//! The XDR Stellar transactions are written in: the few types payments,
//! trustlines and new accounts need.

use nilk_web3::Web3Error;
use nilk_web3::address::stellar::{self, StellarAccount};
use sha2::{Digest, Sha256};

/// An asset: lumens, or a code issued by an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StellarAsset {
    Native,
    /// A code of 1 to 12 letters and digits, and its issuer's `G…`
    /// address.
    Issued {
        code: String,
        issuer: String,
    },
}

impl StellarAsset {
    /// `"native"`, or `CODE:ISSUER` (as `Asset::Token` holds it).
    pub fn parse(text: &str) -> Result<StellarAsset, Web3Error> {
        if text == "native" || text == "XLM" {
            return Ok(StellarAsset::Native);
        }
        let (code, issuer) = text
            .split_once(':')
            .ok_or_else(|| Web3Error::InvalidRequest(format!("{text:?} is not CODE:ISSUER")))?;
        let asset = StellarAsset::Issued {
            code: code.to_owned(),
            issuer: issuer.to_owned(),
        };
        asset.check()?;
        Ok(asset)
    }

    fn check(&self) -> Result<(), Web3Error> {
        if let StellarAsset::Issued { code, issuer } = self {
            if code.is_empty()
                || code.len() > 12
                || !code.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return Err(Web3Error::InvalidRequest(format!(
                    "bad asset code {code:?}"
                )));
            }
            if !matches!(stellar::decode(issuer), Ok(StellarAccount::Account(_))) {
                return Err(Web3Error::InvalidRequest(format!(
                    "bad asset issuer {issuer:?}"
                )));
            }
        }
        Ok(())
    }
}

/// An operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    /// Sends `amount` stroops of `asset` to `destination` (`G…` or `M…`).
    Payment {
        destination: String,
        asset: StellarAsset,
        amount: i64,
    },
    /// Adds, changes or (with limit 0) removes a trustline.
    ChangeTrust { asset: StellarAsset, limit: i64 },
    /// Creates `destination` with `starting_balance` stroops.
    CreateAccount {
        destination: String,
        starting_balance: i64,
    },
}

/// What a transaction is made of before signing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transaction {
    /// `G…` or `M…`.
    pub source: String,
    /// The total fee, in stroops.
    pub fee: u32,
    pub sequence: i64,
    /// Valid between these times (seconds since the Unix epoch); 0 for no
    /// bound.
    pub time_bounds: Option<(u64, u64)>,
    pub memo: Option<String>,
    pub operations: Vec<Operation>,
}

const ENVELOPE_TYPE_TX: u32 = 2;

impl Transaction {
    /// The `Transaction` XDR.
    pub fn to_xdr(&self) -> Result<Vec<u8>, Web3Error> {
        if self.operations.is_empty() || self.operations.len() > 100 {
            return Err(Web3Error::InvalidRequest("1 to 100 operations".into()));
        }
        let mut w = Writer::default();
        w.muxed_account(&self.source)?;
        w.u32(self.fee);
        w.i64(self.sequence);
        match self.time_bounds {
            None => w.u32(0),
            Some((min, max)) => {
                w.u32(1);
                w.u64(min);
                w.u64(max);
            }
        }
        match &self.memo {
            None => w.u32(0),
            Some(text) => {
                if text.len() > 28 {
                    return Err(Web3Error::InvalidRequest(
                        "a text memo is at most 28 bytes".into(),
                    ));
                }
                w.u32(1);
                w.var_opaque(text.as_bytes());
            }
        }
        w.u32(self.operations.len() as u32);
        for op in &self.operations {
            w.u32(0); // no operation source
            match op {
                Operation::CreateAccount {
                    destination,
                    starting_balance,
                } => {
                    w.u32(0);
                    w.account_id(destination)?;
                    w.i64(*starting_balance);
                }
                Operation::Payment {
                    destination,
                    asset,
                    amount,
                } => {
                    w.u32(1);
                    w.muxed_account(destination)?;
                    w.asset(asset)?;
                    w.i64(*amount);
                }
                Operation::ChangeTrust { asset, limit } => {
                    if *asset == StellarAsset::Native {
                        return Err(Web3Error::InvalidRequest("no trustline to lumens".into()));
                    }
                    w.u32(6);
                    w.asset(asset)?;
                    w.i64(*limit);
                }
            }
        }
        w.u32(0); // ext
        Ok(w.0)
    }

    /// The unsigned `TransactionEnvelope` XDR (a v1 envelope with no
    /// signatures), for a wallet to sign.
    pub fn to_envelope_xdr(&self) -> Result<Vec<u8>, Web3Error> {
        let mut w = Writer::default();
        w.u32(ENVELOPE_TYPE_TX);
        w.0.extend(self.to_xdr()?);
        w.u32(0); // signatures
        Ok(w.0)
    }

    /// The transaction's hash on the network with `passphrase`: what
    /// signers sign, and what Horizon calls it.
    pub fn hash(&self, passphrase: &str) -> Result<[u8; 32], Web3Error> {
        let mut hasher = Sha256::new();
        hasher.update(Sha256::digest(passphrase.as_bytes()));
        hasher.update(ENVELOPE_TYPE_TX.to_be_bytes());
        hasher.update(self.to_xdr()?);
        Ok(hasher.finalize().into())
    }
}

/// XDR: big-endian, padded to 4 bytes.
#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u32(&mut self, v: u32) {
        self.0.extend(v.to_be_bytes());
    }

    fn i64(&mut self, v: i64) {
        self.0.extend(v.to_be_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.0.extend(v.to_be_bytes());
    }

    fn var_opaque(&mut self, bytes: &[u8]) {
        self.u32(bytes.len() as u32);
        self.0.extend(bytes);
        self.0.resize(self.0.len() + (4 - bytes.len() % 4) % 4, 0);
    }

    fn account_id(&mut self, address: &str) -> Result<(), Web3Error> {
        match decode(address)? {
            StellarAccount::Account(key) => {
                self.u32(0); // PUBLIC_KEY_TYPE_ED25519
                self.0.extend(key);
                Ok(())
            }
            StellarAccount::Muxed { .. } => Err(Web3Error::InvalidRequest(format!(
                "{address} is a muxed address; a G… address is needed here"
            ))),
        }
    }

    fn muxed_account(&mut self, address: &str) -> Result<(), Web3Error> {
        match decode(address)? {
            StellarAccount::Account(key) => {
                self.u32(0); // KEY_TYPE_ED25519
                self.0.extend(key);
            }
            StellarAccount::Muxed { key, id } => {
                self.u32(0x100); // KEY_TYPE_MUXED_ED25519
                self.u64(id);
                self.0.extend(key);
            }
        }
        Ok(())
    }

    fn asset(&mut self, asset: &StellarAsset) -> Result<(), Web3Error> {
        asset.check()?;
        match asset {
            StellarAsset::Native => self.u32(0),
            StellarAsset::Issued { code, issuer } => {
                let width = if code.len() <= 4 { 4 } else { 12 };
                self.u32(if width == 4 { 1 } else { 2 });
                let mut padded = code.as_bytes().to_vec();
                padded.resize(width, 0);
                self.0.extend(padded);
                self.account_id(issuer)?;
            }
        }
        Ok(())
    }
}

fn decode(address: &str) -> Result<StellarAccount, Web3Error> {
    stellar::decode(address).map_err(|e| Web3Error::InvalidRequest(format!("{address}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: &str = "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ";

    fn payment() -> Transaction {
        Transaction {
            source: G.into(),
            fee: 100,
            sequence: 42,
            time_bounds: None,
            memo: None,
            operations: vec![Operation::Payment {
                destination: G.into(),
                asset: StellarAsset::Native,
                amount: 10_000_000,
            }],
        }
    }

    #[test]
    fn a_payment_has_the_xdr_layout() {
        let xdr = payment().to_xdr().unwrap();
        let key = stellar::decode(G).unwrap();
        let key = key.key();
        let mut expected = Vec::new();
        expected.extend(0u32.to_be_bytes()); // source: ed25519
        expected.extend(key);
        expected.extend(100u32.to_be_bytes()); // fee
        expected.extend(42i64.to_be_bytes()); // sequence
        expected.extend(0u32.to_be_bytes()); // no preconditions
        expected.extend(0u32.to_be_bytes()); // no memo
        expected.extend(1u32.to_be_bytes()); // one operation
        expected.extend(0u32.to_be_bytes()); // no operation source
        expected.extend(1u32.to_be_bytes()); // PAYMENT
        expected.extend(0u32.to_be_bytes()); // destination: ed25519
        expected.extend(key);
        expected.extend(0u32.to_be_bytes()); // native
        expected.extend(10_000_000i64.to_be_bytes());
        expected.extend(0u32.to_be_bytes()); // ext
        assert_eq!(xdr, expected);
    }

    #[test]
    fn an_envelope_wraps_the_transaction() {
        let tx = payment();
        let envelope = tx.to_envelope_xdr().unwrap();
        assert_eq!(&envelope[..4], [0, 0, 0, 2]);
        assert_eq!(&envelope[4..envelope.len() - 4], &tx.to_xdr().unwrap()[..]);
        assert_eq!(&envelope[envelope.len() - 4..], [0, 0, 0, 0]);
    }

    #[test]
    fn the_hash_depends_on_the_network() {
        let tx = payment();
        assert_ne!(
            tx.hash(crate::PUBNET).unwrap(),
            tx.hash(crate::TESTNET).unwrap()
        );
    }

    #[test]
    fn asset_codes_are_padded() {
        let mut w = Writer::default();
        w.asset(&StellarAsset::Issued {
            code: "USDC".into(),
            issuer: G.into(),
        })
        .unwrap();
        assert_eq!(&w.0[..8], [0, 0, 0, 1, b'U', b'S', b'D', b'C']);
        let mut w = Writer::default();
        w.asset(&StellarAsset::Issued {
            code: "LONGCODE".into(),
            issuer: G.into(),
        })
        .unwrap();
        assert_eq!(&w.0[..4], [0, 0, 0, 2]);
        assert_eq!(&w.0[4..16], b"LONGCODE\0\0\0\0");
    }

    #[test]
    fn text_memos_are_padded() {
        let mut tx = payment();
        tx.memo = Some("hi".into());
        let xdr = tx.to_xdr().unwrap();
        let memo = 4 + 32 + 4 + 8 + 4;
        assert_eq!(
            &xdr[memo..memo + 12],
            [0, 0, 0, 1, 0, 0, 0, 2, b'h', b'i', 0, 0]
        );
        tx.memo = Some("x".repeat(29));
        assert!(tx.to_xdr().is_err());
    }

    #[test]
    fn parses_assets() {
        assert_eq!(StellarAsset::parse("native").unwrap(), StellarAsset::Native);
        assert!(StellarAsset::parse(&format!("USDC:{G}")).is_ok());
        assert!(StellarAsset::parse("USDC").is_err());
        assert!(StellarAsset::parse(&format!("TOOLONGASSETCODE:{G}")).is_err());
        assert!(StellarAsset::parse("USDC:GBAD").is_err());
    }
}
