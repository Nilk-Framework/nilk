//! Known-answer tests through the public API, from the standards that
//! define each function. (AES-256-GCM's are in src/aead.rs: they need a
//! fixed nonce, which the public API never takes.)

use std::io::Write;

use nilk_crypto::{hex, hmac_sha256, hmac_sha512, pbkdf2_sha256, sha256, sha512};

fn h(text: &str) -> Vec<u8> {
    hex::decode(text).unwrap()
}

// FIPS 180-4 examples (NIST CSRC "Examples with Intermediate Values"),
// plus the empty string.
const ABC448: &[u8] = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";

#[test]
fn sha256_fips_180_4() {
    let cases: [(&[u8], &str); 3] = [
        (
            b"",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            ABC448,
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
    ];
    for (input, digest) in cases {
        assert_eq!(hex::encode(sha256(input)), digest);
    }
}

#[test]
fn sha512_fips_180_4() {
    let cases: [(&[u8], &str); 3] = [
        (
            b"",
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
        ),
        (
            b"abc",
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
        ),
        (
            ABC448,
            "204a8fc6dda82f0a0ced7beb8e08a41657c16ef468b228a8279be331a703c335\
             96fd15c13b1b07f9aa1d3bea57789ca031ad85c7a71dd70354ec631238ca3445",
        ),
    ];
    for (input, digest) in cases {
        assert_eq!(hex::encode(sha512(input)), digest);
    }
}

#[test]
fn streaming_hashers_match_one_shot_on_a_million_as() {
    // One million 'a's, fed in uneven pieces and through io::Write.
    let mut a256 = nilk_crypto::Sha256::new();
    let mut a512 = nilk_crypto::Sha512::new();
    let chunk = [b'a'; 997];
    let mut left = 1_000_000;
    while left > 0 {
        let n = left.min(chunk.len());
        a256.update(&chunk[..n]);
        a512.write_all(&chunk[..n]).unwrap();
        left -= n;
    }
    assert_eq!(
        hex::encode(a256.finalize()),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
    assert_eq!(
        hex::encode(a512.finalize()),
        "e718483d0ce769644e2e42c7bc15b4638e1f98b13b2044285632a803afa973eb\
         de0ff244877ea60a4cb0432ce577c31beb009c5c2c49aa2e4eadb217ad8cc09b"
    );

    let mut hasher = nilk_crypto::Sha256::new();
    hasher.update("ab").update(b"c");
    assert_eq!(hasher.finalize(), sha256("abc"));
}

// RFC 4231, test cases 1, 2 and 6 (a key longer than the block).

#[test]
fn hmac_rfc_4231() {
    let cases = [
        (
            vec![0x0b; 20],
            b"Hi There".to_vec(),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
            "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cde\
             daa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854",
        ),
        (
            b"Jefe".to_vec(),
            b"what do ya want for nothing?".to_vec(),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
            "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea250554\
             9758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737",
        ),
        (
            vec![0xaa; 131],
            b"Test Using Larger Than Block-Size Key - Hash Key First".to_vec(),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
            "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f352\
             6b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598",
        ),
    ];
    for (key, data, t256, t512) in cases {
        assert_eq!(hex::encode(hmac_sha256(&key, &data)), t256);
        assert_eq!(hex::encode(hmac_sha512(&key, &data)), t512);
        assert!(nilk_crypto::verify_hmac_sha256(&key, &data, &h(t256)));
        assert!(nilk_crypto::verify_hmac_sha512(&key, &data, &h(t512)));
    }
}

#[test]
fn pbkdf2_sha256_known_answers() {
    // RFC 7914 section 11 (first 32 of its 64 bytes; PBKDF2's blocks are
    // independent).
    assert_eq!(
        hex::encode(*pbkdf2_sha256("passwd", "salt", 1)),
        "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc"
    );
    // The RFC 6070 inputs with SHA-256, as published for PBKDF2-HMAC-SHA256
    // and checked against OpenSSL.
    for (rounds, key) in [
        (
            1,
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b",
        ),
        (
            2,
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43",
        ),
        (
            4096,
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a",
        ),
    ] {
        assert_eq!(hex::encode(*pbkdf2_sha256("password", "salt", rounds)), key);
    }
}

#[test]
#[should_panic(expected = "at least one round")]
fn pbkdf2_refuses_zero_rounds() {
    pbkdf2_sha256("password", "salt", 0);
}

#[test]
fn a_password_derived_key_seals_and_opens() {
    let salt = nilk_crypto::random_bytes(16);
    let key = nilk_crypto::aead::Key::from_bytes(&pbkdf2_sha256("correct horse", &salt, 10));
    let sealed = key.seal(b"diary", b"diary/v1");
    let again = nilk_crypto::aead::Key::from_bytes(&pbkdf2_sha256("correct horse", &salt, 10));
    assert_eq!(&again.open(&sealed, b"diary/v1").unwrap()[..], b"diary");
    let wrong = nilk_crypto::aead::Key::from_bytes(&pbkdf2_sha256("wrong horse", &salt, 10));
    assert_eq!(
        wrong.open(&sealed, b"diary/v1"),
        Err(nilk_crypto::Error::Decrypt)
    );
}
