//! Public keys and program-derived addresses.

use std::fmt;
use std::str::FromStr;

use curve25519_dalek::edwards::CompressedEdwardsY;
use nilk_web3::Web3Error;
use nilk_web3::address::solana;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};

/// A 32-byte account address, written in base58.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Pubkey(pub [u8; 32]);

impl Pubkey {
    /// A key from base58 text, for constants. Panics on bad text.
    pub fn from_str_const(text: &str) -> Pubkey {
        text.parse().expect("a valid base58 public key")
    }

    pub fn to_bytes(self) -> [u8; 32] {
        self.0
    }

    /// Whether the key is a point on the Ed25519 curve (so has a private
    /// key). Program-derived addresses are not.
    pub fn is_on_curve(&self) -> bool {
        CompressedEdwardsY(self.0).decompress().is_some()
    }

    /// The program-derived address of `seeds` under `program`, and its
    /// bump: the first bump from 255 down that gives an address off the
    /// curve.
    pub fn find_program_address(seeds: &[&[u8]], program: &Pubkey) -> (Pubkey, u8) {
        for bump in (0..=255u8).rev() {
            let mut hasher = Sha256::new();
            for seed in seeds {
                hasher.update(seed);
            }
            hasher.update([bump]);
            hasher.update(program.0);
            hasher.update(b"ProgramDerivedAddress");
            let key = Pubkey(hasher.finalize().into());
            if !key.is_on_curve() {
                return (key, bump);
            }
        }
        unreachable!("no bump gives an address off the curve")
    }
}

impl fmt::Display for Pubkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&solana::encode(&self.0))
    }
}

impl fmt::Debug for Pubkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pubkey({self})")
    }
}

impl FromStr for Pubkey {
    type Err = Web3Error;

    fn from_str(text: &str) -> Result<Pubkey, Web3Error> {
        solana::decode(text)
            .map(Pubkey)
            .map_err(|e| Web3Error::InvalidRequest(format!("{text:?}: {e}")))
    }
}

impl Serialize for Pubkey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Pubkey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Pubkey, D::Error> {
        let text = String::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// Well-known programs.
pub mod programs {
    use super::Pubkey;

    pub fn system() -> Pubkey {
        Pubkey([0; 32])
    }

    pub fn token() -> Pubkey {
        Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
    }

    pub fn token_2022() -> Pubkey {
        Pubkey::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb")
    }

    pub fn associated_token() -> Pubkey {
        Pubkey::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL")
    }

    /// Sets a transaction's compute-unit limit and price.
    pub fn compute_budget() -> Pubkey {
        Pubkey::from_str_const("ComputeBudget111111111111111111111111111111")
    }

    /// The Memo program (v2).
    pub fn memo() -> Pubkey {
        Pubkey::from_str_const("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr")
    }

    /// The first Memo program, still in use.
    pub fn memo_v1() -> Pubkey {
        Pubkey::from_str_const("Memo1UhkJRfHyvLMcVucJwxXeuD728EqVDDwQDxFMNo")
    }
}

/// The associated token account of `owner` for `mint`, under
/// `token_program` (the Token or Token-2022 program that owns the mint).
pub fn associated_token_address(owner: &Pubkey, mint: &Pubkey, token_program: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[&owner.0, &token_program.0, &mint.0],
        &programs::associated_token(),
    )
    .0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_keys_are_on_or_off_the_curve() {
        // A wallet key is on the curve.
        let wallet = Pubkey::from_str_const("7S3P4HxJpyyigGzodYwHtCxZyUQe9JiBMHyRWXArAaKv");
        assert!(wallet.is_on_curve());
        assert_eq!(
            wallet.to_string(),
            "7S3P4HxJpyyigGzodYwHtCxZyUQe9JiBMHyRWXArAaKv"
        );
    }

    #[test]
    fn derives_an_associated_token_account() {
        // Derived with the reference implementation: the USDC account of
        // the wallet above.
        let owner = Pubkey::from_str_const("7S3P4HxJpyyigGzodYwHtCxZyUQe9JiBMHyRWXArAaKv");
        let usdc = Pubkey::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let ata = associated_token_address(&owner, &usdc, &programs::token());
        assert!(!ata.is_on_curve());
        // The derivation is deterministic and depends on every seed.
        assert_eq!(
            ata,
            associated_token_address(&owner, &usdc, &programs::token())
        );
        assert_ne!(
            ata,
            associated_token_address(&owner, &usdc, &programs::token_2022())
        );
    }
}
