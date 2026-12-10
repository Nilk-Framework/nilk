//! Solana clusters as CAIP-2 ids and as Mobile Wallet Adapter 2 chains,
//! and account addresses from the keys a wallet authorizes.

use nilk_web3::address::solana;
use nilk_web3::{AccountId, ChainId, Namespace, Web3Error};

/// The CAIP-2 reference of Solana testnet (its genesis hash, cut to 32
/// characters).
pub const TESTNET_REFERENCE: &str = "4uhcVJyU9pJkvQyS88uRDiswHXSCkY3z";

/// The MWA 2 chain for mainnet.
pub const MWA_MAINNET: &str = "solana:mainnet";
/// The MWA 2 chain for devnet.
pub const MWA_DEVNET: &str = "solana:devnet";
/// The MWA 2 chain for testnet.
pub const MWA_TESTNET: &str = "solana:testnet";

/// Solana testnet as a CAIP-2 id.
pub fn solana_testnet() -> ChainId {
    ChainId::new(Namespace::SOLANA, TESTNET_REFERENCE).expect("a valid chain id")
}

/// The MWA 2 `chain` parameter for `chain`, or `None` if it isn't a
/// Solana cluster MWA knows.
pub fn mwa_chain(chain: &ChainId) -> Option<&'static str> {
    if *chain == ChainId::SOLANA {
        Some(MWA_MAINNET)
    } else if *chain == ChainId::SOLANA_DEVNET {
        Some(MWA_DEVNET)
    } else if *chain == solana_testnet() {
        Some(MWA_TESTNET)
    } else {
        None
    }
}

/// The CAIP-2 id for an MWA 2 chain (or a legacy cluster name).
pub fn caip_chain(mwa: &str) -> Option<ChainId> {
    match mwa {
        MWA_MAINNET | "mainnet-beta" => Some(ChainId::SOLANA),
        MWA_DEVNET | "devnet" => Some(ChainId::SOLANA_DEVNET),
        MWA_TESTNET | "testnet" => Some(solana_testnet()),
        _ => None,
    }
}

/// The account on `chain` with public key `key`, as a wallet sends it
/// (32 raw bytes).
pub fn account_from_key(chain: &ChainId, key: &[u8]) -> Result<AccountId, Web3Error> {
    let key: &[u8; 32] = key.try_into().map_err(|_| {
        Web3Error::Other(format!(
            "the wallet sent a {}-byte public key, not 32",
            key.len()
        ))
    })?;
    chain
        .account(&solana::encode(key))
        .map_err(|e| Web3Error::Other(format!("bad account from the wallet: {e}")))
}

/// The 32-byte public key of a `solana` account.
pub fn key_of(account: &AccountId) -> Result<[u8; 32], Web3Error> {
    solana::decode(account.address())
        .map_err(|e| Web3Error::InvalidRequest(format!("not a Solana address: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_clusters_both_ways() {
        assert_eq!(mwa_chain(&ChainId::SOLANA), Some("solana:mainnet"));
        assert_eq!(mwa_chain(&ChainId::SOLANA_DEVNET), Some("solana:devnet"));
        assert_eq!(mwa_chain(&solana_testnet()), Some("solana:testnet"));
        assert_eq!(mwa_chain(&ChainId::ETHEREUM), None);
        for chain in [ChainId::SOLANA, ChainId::SOLANA_DEVNET, solana_testnet()] {
            assert_eq!(caip_chain(mwa_chain(&chain).unwrap()), Some(chain));
        }
        assert_eq!(caip_chain("mainnet-beta"), Some(ChainId::SOLANA));
        assert_eq!(caip_chain("solana:localnet"), None);
    }

    #[test]
    fn keys_become_base58_addresses() {
        let account = account_from_key(&ChainId::SOLANA, &[0; 32]).unwrap();
        assert_eq!(account.address(), "11111111111111111111111111111111");
        assert_eq!(account.chain(), &ChainId::SOLANA);
        assert_eq!(key_of(&account).unwrap(), [0; 32]);

        let mut key = [0u8; 32];
        key[31] = 1;
        let account = account_from_key(&ChainId::SOLANA_DEVNET, &key).unwrap();
        assert_eq!(key_of(&account).unwrap(), key);
    }

    #[test]
    fn rejects_keys_of_the_wrong_length() {
        assert!(account_from_key(&ChainId::SOLANA, &[1; 31]).is_err());
        assert!(account_from_key(&ChainId::SOLANA, &[1; 33]).is_err());
    }
}
