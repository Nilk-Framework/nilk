//! Key derivation: BIP-32 over secp256k1 for EVM chains, SLIP-10 over
//! ed25519 for Solana and Stellar.
//!
//! - EVM: `m/44'/60'/0'/0/n`
//! - Solana: `m/44'/501'/n'/0'`
//! - Stellar (SEP-5): `m/44'/148'/n'`

use hmac::{Hmac, KeyInit, Mac};
use k256::elliptic_curve::ff::PrimeField;
use k256::{FieldBytes, Scalar};
use nilk_web3::Web3Error;
use sha2::Sha512;
use zeroize::{Zeroize, Zeroizing};

/// Marks a hardened index.
pub(crate) const H: u32 = 0x8000_0000;

/// A private key and its chain code.
pub(crate) struct ExtendedKey {
    pub(crate) key: Zeroizing<[u8; 32]>,
    pub(crate) chain_code: Zeroizing<[u8; 32]>,
}

fn hmac_sha512(key: &[u8], parts: &[&[u8]]) -> ExtendedKey {
    let mut mac = <Hmac<Sha512> as KeyInit>::new_from_slice(key).expect("any key length");
    for part in parts {
        mac.update(part);
    }
    let mut out = Zeroizing::new([0u8; 64]);
    out.copy_from_slice(&mac.finalize().into_bytes());
    let mut key = Zeroizing::new([0u8; 32]);
    let mut chain_code = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&out[..32]);
    chain_code.copy_from_slice(&out[32..]);
    ExtendedKey { key, chain_code }
}

fn invalid() -> Web3Error {
    // Probability below 2^-127 per step; BIP-32 says to skip the index.
    Web3Error::Other("this index derives an invalid key; use the next one".into())
}

// ---------------------------------------------------------------------------
// BIP-32, secp256k1

fn scalar(bytes: &[u8; 32]) -> Option<Scalar> {
    Option::from(Scalar::from_repr(FieldBytes::from(*bytes)))
}

/// The BIP-32 master key of `seed`.
pub(crate) fn secp256k1_master(seed: &[u8]) -> Result<ExtendedKey, Web3Error> {
    let master = hmac_sha512(b"Bitcoin seed", &[seed]);
    match scalar(&master.key) {
        Some(k) if !bool::from(k.is_zero()) => Ok(master),
        _ => Err(invalid()),
    }
}

/// The BIP-32 child `index` of `parent`.
pub(crate) fn secp256k1_child(parent: &ExtendedKey, index: u32) -> Result<ExtendedKey, Web3Error> {
    let mut parent_scalar = scalar(&parent.key).ok_or_else(invalid)?;
    let child = if index & H != 0 {
        hmac_sha512(
            parent.chain_code.as_ref(),
            &[&[0], parent.key.as_ref(), &index.to_be_bytes()],
        )
    } else {
        let signing = k256::ecdsa::SigningKey::from_bytes(&FieldBytes::from(*parent.key))
            .map_err(|_| invalid())?;
        let public = signing.verifying_key().to_sec1_point(true);
        hmac_sha512(
            parent.chain_code.as_ref(),
            &[public.as_bytes(), &index.to_be_bytes()],
        )
    };
    let mut tweak = scalar(&child.key).ok_or_else(invalid)?;
    let mut sum = tweak + parent_scalar;
    tweak.zeroize();
    parent_scalar.zeroize();
    if bool::from(sum.is_zero()) {
        return Err(invalid());
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&sum.to_repr());
    sum.zeroize();
    Ok(ExtendedKey {
        key,
        chain_code: child.chain_code,
    })
}

/// The secp256k1 key at `path` from `seed`.
pub(crate) fn secp256k1_path(seed: &[u8], path: &[u32]) -> Result<ExtendedKey, Web3Error> {
    let mut key = secp256k1_master(seed)?;
    for &index in path {
        key = secp256k1_child(&key, index)?;
    }
    Ok(key)
}

/// The EVM signing key for account `n`: `m/44'/60'/0'/0/n`.
pub(crate) fn evm_key(seed: &[u8], n: u32) -> Result<k256::ecdsa::SigningKey, Web3Error> {
    if n & H != 0 {
        return Err(Web3Error::InvalidRequest("account index too large".into()));
    }
    let key = secp256k1_path(seed, &[44 | H, 60 | H, H, 0, n])?;
    k256::ecdsa::SigningKey::from_bytes(&FieldBytes::from(*key.key)).map_err(|_| invalid())
}

// ---------------------------------------------------------------------------
// SLIP-10, ed25519

/// The SLIP-10 ed25519 master key of `seed`.
pub(crate) fn ed25519_master(seed: &[u8]) -> ExtendedKey {
    hmac_sha512(b"ed25519 seed", &[seed])
}

/// The SLIP-10 child `index` of `parent`. Ed25519 has only hardened
/// children, so `index` is always hardened.
pub(crate) fn ed25519_child(parent: &ExtendedKey, index: u32) -> ExtendedKey {
    hmac_sha512(
        parent.chain_code.as_ref(),
        &[&[0], parent.key.as_ref(), &(index | H).to_be_bytes()],
    )
}

/// The ed25519 key at `path` (every index hardened) from `seed`.
pub(crate) fn ed25519_path(seed: &[u8], path: &[u32]) -> ExtendedKey {
    let mut key = ed25519_master(seed);
    for &index in path {
        key = ed25519_child(&key, index);
    }
    key
}

fn ed25519_signing_key(key: &ExtendedKey) -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&key.key)
}

fn hardened_index(n: u32) -> Result<u32, Web3Error> {
    if n & H != 0 {
        return Err(Web3Error::InvalidRequest("account index too large".into()));
    }
    Ok(n | H)
}

/// The Solana key for account `n`: `m/44'/501'/n'/0'`.
pub(crate) fn solana_key(seed: &[u8], n: u32) -> Result<ed25519_dalek::SigningKey, Web3Error> {
    let n = hardened_index(n)?;
    Ok(ed25519_signing_key(&ed25519_path(
        seed,
        &[44 | H, 501 | H, n, H],
    )))
}

/// The Stellar key for account `n` (SEP-5): `m/44'/148'/n'`.
pub(crate) fn stellar_key(seed: &[u8], n: u32) -> Result<ed25519_dalek::SigningKey, Web3Error> {
    let n = hardened_index(n)?;
    Ok(ed25519_signing_key(&ed25519_path(
        seed,
        &[44 | H, 148 | H, n],
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::{from_hex, hex};

    #[test]
    fn slip10_ed25519_vector_1() {
        // SLIP-0010, "Test vector 1 for ed25519".
        let seed = from_hex("000102030405060708090a0b0c0d0e0f").unwrap();
        let m = ed25519_master(&seed);
        assert_eq!(
            hex(m.key.as_ref()),
            "2b4be7f19ee27bbf30c667b642d5f4aa69fd169872f8fc3059c08ebae2eb19e7"
        );
        assert_eq!(
            hex(m.chain_code.as_ref()),
            "90046a93de5380a72b5e45010748567d5ea02bbf6522f979e05c0d8d8ca9fffb"
        );
        let child = ed25519_child(&m, 0);
        assert_eq!(
            hex(child.key.as_ref()),
            "68e0fe46dfb67e368c75379acec591dad19df3cde26e63b93a8e704f1dade7a3"
        );
        assert_eq!(
            hex(child.chain_code.as_ref()),
            "8b59aa11380b624e81507a27fedda59fea6d0b779a778918a2fd3590e16e9c69"
        );
        assert_eq!(
            hex(ed25519_signing_key(&child).verifying_key().as_bytes()),
            "8c8a13df77a28f3445213a0f432fde644acaa215fc72dcdf300d5efaa85d350c"
        );
    }

    #[test]
    fn bip32_vector_1() {
        // BIP-32, test vector 1: m and m/0H.
        let seed = from_hex("000102030405060708090a0b0c0d0e0f").unwrap();
        let m = secp256k1_master(&seed).unwrap();
        assert_eq!(
            hex(m.key.as_ref()),
            "e8f32e723decf4051aefac8e2c93c9c5b214313817cdb01a1494b917c8436b35"
        );
        assert_eq!(
            hex(m.chain_code.as_ref()),
            "873dff81c02f525623fd1fe5167eac3a55a049de3d314bb42ee227ffed37d508"
        );
        let child = secp256k1_child(&m, H).unwrap();
        assert_eq!(
            hex(child.key.as_ref()),
            "edb2e14f9ee77d26dd93b4ecede8d16ed408ce149b6cd80b0715a2d911a0afea"
        );
        assert_eq!(
            hex(child.chain_code.as_ref()),
            "47fdacbd0f1097043b78c63c20c34ef4ed9a111d980047ad16282c7ae6236141"
        );
    }

    #[test]
    fn bip32_hardened_and_normal_children_differ() {
        let seed = [7u8; 64];
        let m = secp256k1_master(&seed).unwrap();
        let a = secp256k1_child(&m, 0).unwrap();
        let b = secp256k1_child(&m, H).unwrap();
        assert_ne!(*a.key, *b.key);
    }
}
