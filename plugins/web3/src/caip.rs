//! Chain and account ids that work across chains: [CAIP-2] chain ids
//! (`eip155:1`) and [CAIP-10] account ids (`eip155:1:0xab…`), the forms
//! WalletConnect uses.
//!
//! [CAIP-2]: https://github.com/ChainAgnostic/CAIPs/blob/main/CAIPs/caip-2.md
//! [CAIP-10]: https://github.com/ChainAgnostic/CAIPs/blob/main/CAIPs/caip-10.md

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Why a chain or account id did not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseIdError {
    kind: &'static str,
    reason: &'static str,
}

impl fmt::Display for ParseIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid {}: {}", self.kind, self.reason)
    }
}

impl std::error::Error for ParseIdError {}

fn err(kind: &'static str, reason: &'static str) -> ParseIdError {
    ParseIdError { kind, reason }
}

/// A chain's family, like `eip155` (EVM chains), `solana` or `stellar`:
/// 3 to 8 characters out of `-`, `a`-`z` and `0`-`9`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Namespace(String);

impl Namespace {
    /// EVM chains.
    pub const EIP155: &'static str = "eip155";
    pub const SOLANA: &'static str = "solana";
    pub const STELLAR: &'static str = "stellar";

    /// `namespace` if it is valid.
    ///
    /// ```
    /// use nilk_web3::Namespace;
    /// assert!(Namespace::new("eip155").is_ok());
    /// assert!(Namespace::new("EIP155").is_err());
    /// ```
    pub fn new(namespace: &str) -> Result<Namespace, ParseIdError> {
        let ok = (3..=8).contains(&namespace.len())
            && namespace
                .bytes()
                .all(|b| b == b'-' || b.is_ascii_lowercase() || b.is_ascii_digit());
        if ok {
            Ok(Namespace(namespace.to_owned()))
        } else {
            Err(err(
                "namespace",
                "use 3 to 8 characters out of -, a-z and 0-9",
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A chain: its namespace and its reference within it (CAIP-2), like
/// `eip155:1` (Ethereum) or `solana:5eykt4UsFv8P8NJdTREpY1vzqKqZKvdp`.
///
/// ```
/// use nilk_web3::ChainId;
/// let chain: ChainId = "eip155:11155111".parse().unwrap();
/// assert_eq!(chain, ChainId::ETHEREUM_SEPOLIA);
/// assert_eq!(chain.namespace(), "eip155");
/// assert_eq!(chain.reference(), "11155111");
/// assert_eq!(chain.to_string(), "eip155:11155111");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChainId {
    // Both validated; `Cow` so the constants need no allocation.
    namespace: std::borrow::Cow<'static, str>,
    reference: std::borrow::Cow<'static, str>,
}

impl ChainId {
    pub const ETHEREUM: ChainId = ChainId::constant("eip155", "1");
    pub const ETHEREUM_SEPOLIA: ChainId = ChainId::constant("eip155", "11155111");
    pub const SOLANA: ChainId = ChainId::constant("solana", "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdp");
    pub const SOLANA_DEVNET: ChainId =
        ChainId::constant("solana", "EtWTRABZaYq6iMfeYKouRu166VU2xqa1");
    pub const STELLAR: ChainId = ChainId::constant("stellar", "pubnet");
    pub const STELLAR_TESTNET: ChainId = ChainId::constant("stellar", "testnet");

    const fn constant(namespace: &'static str, reference: &'static str) -> ChainId {
        ChainId {
            namespace: std::borrow::Cow::Borrowed(namespace),
            reference: std::borrow::Cow::Borrowed(reference),
        }
    }

    /// The chain `reference` of `namespace`, if both are valid.
    ///
    /// ```
    /// use nilk_web3::ChainId;
    /// assert_eq!(ChainId::new("eip155", "1").unwrap(), ChainId::ETHEREUM);
    /// ```
    pub fn new(namespace: &str, reference: &str) -> Result<ChainId, ParseIdError> {
        let namespace = Namespace::new(namespace)?;
        let ok = (1..=32).contains(&reference.len())
            && reference
                .bytes()
                .all(|b| b == b'-' || b == b'_' || b.is_ascii_alphanumeric());
        if !ok {
            return Err(err(
                "chain reference",
                "use 1 to 32 characters out of -, _, a-z, A-Z and 0-9",
            ));
        }
        Ok(ChainId {
            namespace: namespace.0.into(),
            reference: reference.to_owned().into(),
        })
    }

    /// An EVM chain by its chain id: `ChainId::evm(137)` is Polygon.
    pub fn evm(chain_id: u64) -> ChainId {
        ChainId {
            namespace: Namespace::EIP155.into(),
            reference: chain_id.to_string().into(),
        }
    }

    /// Like `eip155`.
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// Like `1`.
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// The EVM chain id, for an `eip155` chain.
    pub fn evm_chain_id(&self) -> Option<u64> {
        (self.namespace == Namespace::EIP155)
            .then(|| self.reference.parse().ok())
            .flatten()
    }

    /// The account `address` on this chain.
    pub fn account(&self, address: &str) -> Result<AccountId, ParseIdError> {
        AccountId::new(self.clone(), address)
    }
}

impl fmt::Display for ChainId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.reference)
    }
}

impl FromStr for ChainId {
    type Err = ParseIdError;

    fn from_str(s: &str) -> Result<ChainId, ParseIdError> {
        let (namespace, reference) = s
            .split_once(':')
            .ok_or_else(|| err("chain id", "expected <namespace>:<reference>"))?;
        ChainId::new(namespace, reference)
    }
}

/// An account on a chain (CAIP-10): `<chain id>:<address>`, like
/// `eip155:1:0xab16a96D359eC26a11e2C2b3d8f8B8942d5Bfcdb`.
///
/// The address is only checked against CAIP-10's grammar here; the
/// [`address`](crate::address) module checks it for its chain.
///
/// ```
/// use nilk_web3::{AccountId, ChainId};
/// let id: AccountId = "eip155:1:0xab16a96D359eC26a11e2C2b3d8f8B8942d5Bfcdb".parse().unwrap();
/// assert_eq!(id.chain(), &ChainId::ETHEREUM);
/// assert_eq!(id.address(), "0xab16a96D359eC26a11e2C2b3d8f8B8942d5Bfcdb");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId {
    chain: ChainId,
    address: String,
}

impl AccountId {
    /// `address` on `chain`, if it is 1 to 128 characters out of `-`, `.`,
    /// `%`, `a`-`z`, `A`-`Z` and `0`-`9`.
    pub fn new(chain: ChainId, address: &str) -> Result<AccountId, ParseIdError> {
        let ok = (1..=128).contains(&address.len())
            && address
                .bytes()
                .all(|b| matches!(b, b'-' | b'.' | b'%') || b.is_ascii_alphanumeric());
        if !ok {
            return Err(err(
                "account address",
                "use 1 to 128 characters out of -, ., %, a-z, A-Z and 0-9",
            ));
        }
        Ok(AccountId {
            chain,
            address: address.to_owned(),
        })
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn namespace(&self) -> &str {
        self.chain.namespace()
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.chain, self.address)
    }
}

impl FromStr for AccountId {
    type Err = ParseIdError;

    fn from_str(s: &str) -> Result<AccountId, ParseIdError> {
        let (chain, address) = s
            .rsplit_once(':')
            .ok_or_else(|| err("account id", "expected <namespace>:<reference>:<address>"))?;
        AccountId::new(chain.parse()?, address)
    }
}

macro_rules! serde_as_string {
    ($($ty:ty),*) => {$(
        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                s.parse().map_err(serde::de::Error::custom)
            }
        }
    )*};
}

serde_as_string!(ChainId, AccountId);

impl Serialize for Namespace {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Namespace {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Namespace::new(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_ids_round_trip() {
        for s in [
            "eip155:1",
            "eip155:11155111",
            "solana:5eykt4UsFv8P8NJdTREpY1vzqKqZKvdp",
            "stellar:pubnet",
            "cosmos:cosmoshub-3",
            "abc:a",
            "abcdefgh:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ] {
            let id: ChainId = s.parse().unwrap();
            assert_eq!(id.to_string(), s);
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, format!("\"{s}\""));
            assert_eq!(serde_json::from_str::<ChainId>(&json).unwrap(), id);
        }
        for s in [
            "eip155:1:0xab16a96D359eC26a11e2C2b3d8f8B8942d5Bfcdb",
            "solana:5eykt4UsFv8P8NJdTREpY1vzqKqZKvdp:7S3P4HxJpyyigGzodYwHtCxZyUQe9JiBMHyRWXArAaKv",
            "stellar:pubnet:GBZXN7PIRZGNMHGA7MUUUF4GWPY5AYPV6LY4UV2GL6VJGIQRXFDNMADI",
        ] {
            let id: AccountId = s.parse().unwrap();
            assert_eq!(id.to_string(), s);
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(serde_json::from_str::<AccountId>(&json).unwrap(), id);
        }
    }

    #[test]
    fn invalid_ids_are_rejected() {
        for s in [
            "",
            "eip155",
            "ei:1",
            "abcdefghi:1",
            "EIP155:1",
            "eip155:",
            "eip155:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "eip155:1/2",
            "eip 155:1",
        ] {
            assert!(s.parse::<ChainId>().is_err(), "{s}");
        }
        for s in [
            "eip155:1",
            "eip155:1:",
            "eip155:1:0x!",
            &format!("eip155:1:{}", "a".repeat(129)),
        ] {
            assert!(s.parse::<AccountId>().is_err(), "{s}");
        }
        assert!(serde_json::from_str::<ChainId>("\"nope\"").is_err());
    }

    #[test]
    fn constants_are_valid_and_evm_ids_convert() {
        for c in [
            ChainId::ETHEREUM,
            ChainId::ETHEREUM_SEPOLIA,
            ChainId::SOLANA,
            ChainId::SOLANA_DEVNET,
            ChainId::STELLAR,
            ChainId::STELLAR_TESTNET,
        ] {
            assert_eq!(c.to_string().parse::<ChainId>().unwrap(), c);
        }
        assert_eq!(ChainId::evm(1), ChainId::ETHEREUM);
        assert_eq!(ChainId::ETHEREUM_SEPOLIA.evm_chain_id(), Some(11155111));
        assert_eq!(ChainId::SOLANA.evm_chain_id(), None);
    }
}
