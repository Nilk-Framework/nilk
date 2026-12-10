//! BIP-39: entropy, recovery phrases and the seed.
//!
//! The wallet stores the entropy (16 to 32 bytes), not the phrase or the
//! seed: the phrase is rebuilt from it for export, and the seed for each
//! signature. Only the English word list is accepted.

use std::fmt::Write;

use bip39::{Language, Mnemonic};
use nilk_web3::Web3Error;
use sha2::Sha512;
use zeroize::Zeroizing;

/// Bytes of entropy in a new wallet: 24 words.
pub(crate) const NEW_ENTROPY_LEN: usize = 32;

/// PBKDF2 rounds BIP-39 sets for the seed.
const SEED_ROUNDS: u32 = 2048;

/// Fresh entropy from the operating system's random source.
pub(crate) fn generate_entropy() -> Result<Zeroizing<Vec<u8>>, Web3Error> {
    let mut entropy = Zeroizing::new(vec![0u8; NEW_ENTROPY_LEN]);
    getrandom::fill(&mut entropy)
        .map_err(|e| Web3Error::Other(format!("no random numbers: {e}")))?;
    Ok(entropy)
}

/// The entropy behind `phrase`, after checking its words and checksum.
/// Case and extra spaces don't matter.
pub(crate) fn phrase_to_entropy(phrase: &str) -> Result<Zeroizing<Vec<u8>>, Web3Error> {
    let mut normalized = Zeroizing::new(String::with_capacity(phrase.len()));
    for (i, word) in phrase.split_whitespace().enumerate() {
        if i > 0 {
            normalized.push(' ');
        }
        for c in word.chars() {
            normalized.push(c.to_ascii_lowercase());
        }
    }
    let mnemonic = Mnemonic::parse_in_normalized(Language::English, &normalized)
        .map_err(|e| Web3Error::InvalidRequest(format!("not a recovery phrase: {e}")))?;
    let (array, len) = mnemonic.to_entropy_array();
    let array = Zeroizing::new(array);
    Ok(Zeroizing::new(array[..len].to_vec()))
}

/// The phrase for `entropy`, words separated by one space.
pub(crate) fn entropy_to_phrase(entropy: &[u8]) -> Result<Zeroizing<String>, Web3Error> {
    let mnemonic = mnemonic(entropy)?;
    // Sized up front, so the string never moves and leaves a copy behind.
    let mut phrase = Zeroizing::new(String::with_capacity(24 * 9));
    for (i, word) in mnemonic.words().enumerate() {
        if i > 0 {
            phrase.push(' ');
        }
        phrase
            .write_str(word)
            .map_err(|_| Web3Error::Other("phrase too long".into()))?;
    }
    Ok(phrase)
}

/// The 64-byte BIP-39 seed for `entropy`, with `passphrase` (empty for
/// the wallet; BIP-39 passphrases are not offered).
pub(crate) fn seed(entropy: &[u8], passphrase: &str) -> Result<Zeroizing<[u8; 64]>, Web3Error> {
    let phrase = entropy_to_phrase(entropy)?;
    let mut salt = Zeroizing::new(String::with_capacity(8 + passphrase.len()));
    salt.push_str("mnemonic");
    salt.push_str(passphrase);
    let mut seed = Zeroizing::new([0u8; 64]);
    pbkdf2::pbkdf2_hmac::<Sha512>(
        phrase.as_bytes(),
        salt.as_bytes(),
        SEED_ROUNDS,
        seed.as_mut(),
    );
    Ok(seed)
}

fn mnemonic(entropy: &[u8]) -> Result<Mnemonic, Web3Error> {
    Mnemonic::from_entropy_in(Language::English, entropy)
        .map_err(|e| Web3Error::Other(format!("bad wallet entropy: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoding::hex;

    const ABANDON: &str = "abandon abandon abandon abandon abandon abandon abandon abandon \
                           abandon abandon abandon about";

    #[test]
    fn bip39_vector_with_trezor_passphrase() {
        // BIP-39 reference vectors (trezor/python-mnemonic vectors.json).
        let entropy = phrase_to_entropy(ABANDON).unwrap();
        assert_eq!(hex(&entropy), "00000000000000000000000000000000");
        let seed = seed(&entropy, "TREZOR").unwrap();
        assert_eq!(
            hex(seed.as_ref()),
            "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e5349553\
             1f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04"
        );
    }

    #[test]
    fn bip39_seed_without_passphrase() {
        let entropy = phrase_to_entropy(ABANDON).unwrap();
        let seed = seed(&entropy, "").unwrap();
        assert_eq!(
            hex(seed.as_ref()),
            "5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc1\
             9a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4"
        );
    }

    #[test]
    fn phrases_round_trip_and_normalize() {
        let entropy = phrase_to_entropy("  Abandon ABANDON abandon abandon abandon abandon\nabandon abandon abandon abandon abandon about ").unwrap();
        assert_eq!(
            entropy_to_phrase(&entropy).unwrap().as_str(),
            ABANDON.split_whitespace().collect::<Vec<_>>().join(" ")
        );
        let fresh = generate_entropy().unwrap();
        let phrase = entropy_to_phrase(&fresh).unwrap();
        assert_eq!(phrase.split(' ').count(), 24);
        assert_eq!(*phrase_to_entropy(&phrase).unwrap(), *fresh);
    }

    #[test]
    fn a_bad_checksum_is_refused() {
        let bad = ABANDON.replace("about", "abandon");
        assert!(phrase_to_entropy(&bad).is_err());
        assert!(phrase_to_entropy("not a phrase at all").is_err());
    }
}
