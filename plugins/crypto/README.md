# nilk-crypto

Everyday cryptography for [Nilk](https://nilk.dev) apps: secure random
bytes and UUIDs, SHA-256 and SHA-512, HMAC, constant-time comparison,
PBKDF2 and AES-256-GCM.

```rust
let id = nilk_crypto::uuid_v4();
let digest = nilk_crypto::sha256(&data);
let tag = nilk_crypto::hmac_sha256(&key, &message);

let key = nilk_crypto::aead::Key::generate();
let sealed = key.seal(&plaintext, b"notes/v1"); // random nonce, prepended
let opened = key.open(&sealed, b"notes/v1")?;
```

Pure Rust on audited RustCrypto crates (`getrandom`, `sha2`, `hmac`,
`pbkdf2`, `aes-gcm`), so it works the same on Android, iOS and in tests.
Nonces are always random, keys are wiped on drop, and there are no raw
block-cipher modes. See the [docs](https://nilk.dev/docs/plugins/crypto).
