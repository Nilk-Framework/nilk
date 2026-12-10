# Embedded wallet design

Issue #62, for review. Covers the key storage, unlock model, derivation,
backup and restore of `nilk-embedded-wallet` (#63 to #68), and how it
answers the key-related threats in [the Web3 threat model](web3-threat-model.md)
(#32).

The embedded wallet is **experimental and opt-in**. No other crate
depends on it, `nilk-web3` doesn't mention it in its defaults, and its
README and crate docs say it hasn't had an outside review. An app that
wants it adds the crate and registers `EmbeddedWallet` as a connector.

## Summary

- The wallet is one BIP-39 secret: 16 to 32 bytes of entropy (24 words
  for wallets made on the device, 12 to 24 accepted on import).
- The entropy is encrypted in Rust with XChaCha20-Poly1305 under a random
  32-byte **data key**.
- The data key is **wrapped** by a **hardware key** that the app can use
  but never read: an AES-256-GCM key in the Android Keystore (StrongBox
  when the device has one), or a P-256 key in the iOS Secure Enclave
  used with ECIES. Using the hardware key needs the user's biometrics (or
  passcode) every time.
- The wrapped data key, the ciphertext and the public addresses are kept
  through `nilk-secure-storage`.
- Every signature asks the user to unlock. Rust unwraps the data key,
  decrypts the entropy, derives the one private key it needs, signs, and
  zeroizes everything before returning.

## Key storage

### The record

One record per app, stored with `nilk-secure-storage` under
`nilk.embedded_wallet.v1`, as JSON:

| Field | Content | Secret? |
|---|---|---|
| `version` | `1` | no |
| `wrapped_key` | the data key, wrapped by the hardware key | no, without the hardware key |
| `nonce` | 24 random bytes (XChaCha20) | no |
| `ciphertext` | the entropy, encrypted, with its Poly1305 tag | no, without the data key |
| `addresses` | EVM, Solana and Stellar addresses, by account index | public |

The associated data of the encryption is the fixed string
`nilk.embedded_wallet/v1/entropy`, so the ciphertext can't be reused for
another purpose or format version. A new data key and nonce are made for
every wallet. Nothing in the record is useful without the hardware key;
it's kept in secure storage anyway, so it doesn't travel in backups
(below).

The addresses are stored so that connecting and showing the account
don't need an unlock. They are public; storing them reveals nothing an
on-chain observer doesn't know.

### Why envelope encryption

The hardware keys can't do what the wallet needs: neither the Keystore
nor the Secure Enclave can do secp256k1 or ed25519, and neither can hold
a BIP-32 tree. So the seed must be usable in software, and the hardware
key's job is to make the stored seed useless off the device and without
the user. Wrapping a small data key, rather than encrypting the entropy
with the hardware key directly, keeps the native code identical for
both platforms (32 bytes in, 32 bytes out), lets the format change
without touching native code, and keeps the entropy itself on the Rust
side only.

### Android (#63)

- An AES-256-GCM key under an alias (`nilk.embedded_wallet`) in
  `AndroidKeyStore`, `PURPOSE_ENCRYPT | PURPOSE_DECRYPT`, no padding,
  random IVs chosen by the Keystore.
- `setIsStrongBoxBacked(true)` when the device has
  `FEATURE_STRONGBOX_KEYSTORE`; if generation still fails with
  `StrongBoxUnavailableException`, the key is made in the TEE instead.
- `setUserAuthenticationRequired(true)` with a validity of 0 seconds
  (`setUserAuthenticationParameters(0, …)` on Android 11+, the default
  per-use behaviour on 9 and 10): every encrypt or decrypt needs its own
  authentication, through `BiometricPrompt.CryptoObject`, so the Keystore
  itself refuses a cipher that wasn't authenticated.
- With biometrics enrolled: `AUTH_BIOMETRIC_STRONG` only, and
  `setInvalidatedByBiometricEnrollment(true)`.
- Without biometrics, on Android 11+ with a screen lock: the key needs
  the device credential (PIN, pattern or password), `AUTH_DEVICE_CREDENTIAL`.
- Without either, or below Android 9 (API 28): no wallet can be made
  (`no_authentication`, `unsupported`). There is no software fallback.
- The prompt is the platform `android.hardware.biometrics.BiometricPrompt`
  (API 28). Nilk's plugin build has no Gradle dependencies, so
  `androidx.biometric` isn't available; this is also why the minimum is
  Android 9.
- The data key arrives from Rust as a `ByteArray`, is encrypted, and the
  array is filled with zeros. On unwrap the plaintext array is zeroed
  after the reply is encoded.
- Errors are reported by code only. Exception messages aren't forwarded,
  and nothing is logged.

### iOS (#64)

- A P-256 key made with `kSecAttrTokenIDSecureEnclave`, permanent, tagged
  with the alias. The private key never leaves the Secure Enclave.
- Access control: `kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly` with
  `[.privateKeyUsage, .biometryCurrentSet]`, or
  `[.privateKeyUsage, .devicePasscode]` when no biometrics are enrolled.
  No passcode: no wallet (`no_authentication`). The simulator has no
  Secure Enclave (`unsupported`); device testing needs an iPhone.
- Wrapping is `SecKeyCreateEncryptedData` with the public key and
  `eciesEncryptionCofactorVariableIVX963SHA256AESGCM`, which needs no
  prompt. Unwrapping is `SecKeyCreateDecryptedData` with the private key,
  which shows Face ID or Touch ID (or the passcode) with the app's
  prompt text through `LAContext.localizedReason`. A fresh `LAContext`
  is used for each unwrap, so an earlier unlock is never reused.
- `NSFaceIDUsageDescription` is added to the app's Info.plist by the
  plugin metadata.

### What crosses the plugin channel

The plugin channel is an in-process call (JNI or a C function), not IPC.

- Wrap: the plaintext data key goes from Rust to native code.
- Unwrap: the wrapped key goes down, the plaintext data key comes back.
- The entropy, the seed, the phrase and private keys never cross it.

This is a narrow exception to rule 4 of the threat model, which allows
the wrapped data key on the channel. The plaintext data key has to reach
Rust, because decryption happens in Rust. The CBOR buffers the channel
makes aren't zeroized (Rust zeroizes its own copies, Kotlin and Swift
zero theirs). The alternative, decrypting the entropy in native code and
passing it to Rust, would put a more valuable secret on the channel and
in two more languages' memory. **Reviewers: rule 4 should be amended to
say "the data key, wrapped or, during an unlock, in clear", or this
design changed.**

## Unlock model

- **Per signature.** Each `request` (sign a message, typed data or a
  transaction) shows the system prompt. Nothing is cached between
  signatures; there is no "unlocked" state to steal. `disconnect` ends
  the session (it "locks" only in the sense that a new connect is
  needed); it does not delete anything.
- **Before the prompt,** the connector checks the request: the session is
  live, the account is this wallet's, the chain is served, a Stellar
  network passphrase is known, an RPC URL is set when the request asks to
  send. So the user is never asked to unlock for a request that would
  fail.
- **The user action.** `nilk_web3::Wallet::sign` only starts from a press
  or tap. Apps should show `TxConfirmSheet` (the decoded summary) before
  calling it, as the threat model's rule 2 asks; the connector can't
  check that the sheet was shown, which is a gap (below).
- **Concurrency.** Unlocks, creation, import, export and deletion run one
  at a time, so two prompts can't overlap.
- **Memory.** The data key is `Zeroizing<[u8; 32]>`, the entropy
  `Zeroizing<Vec<u8>>`, the seed `Zeroizing<[u8; 64]>`, BIP-32 and
  SLIP-10 intermediate keys and chain codes are `Zeroizing`, and scalars
  are zeroized after use. `k256` and `ed25519-dalek` signing keys zeroize
  on drop. The exported phrase is a `nilk_web3::Secret<String>`, which
  can't be printed or serialized and is wiped on drop. What this doesn't
  cover: copies the allocator or the compiler made, swap, and a process
  memory reader.

### Biometric change, passcode removal

- Android: enrolling or removing a fingerprint or face permanently
  invalidates a biometric-bound key (`KeyPermanentlyInvalidatedException`).
  The plugin reports `key_invalidated`.
- iOS: `.biometryCurrentSet` makes the key unusable after any change to
  enrolled biometrics; turning the passcode off deletes
  `WhenPasscodeSet` items. Reported as `key_invalidated`.
- In both cases the wallet can only be restored from its recovery phrase:
  the app shows a "restore from your recovery phrase" screen, calls
  `delete()` and then `import()`. This is deliberate. A new fingerprint
  added by someone who knows the passcode must not open the wallet.
- The device-credential mode on Android (no biometrics) is not
  invalidated by enrollment; a later-enrolled fingerprint doesn't unlock
  it either, since the key only accepts the credential.

### Lockout

Too many failed biometric attempts lock biometrics until the passcode is
entered at the system level (`locked_out`). The wallet doesn't offer a
passcode fallback for a biometric-bound key: the key itself only accepts
biometrics.

## Derivation

From the BIP-39 seed (PBKDF2-HMAC-SHA512, 2048 rounds, salt `mnemonic`,
no passphrase):

| Chain | Scheme | Path |
|---|---|---|
| EVM | BIP-32, secp256k1 | `m/44'/60'/0'/0/n` |
| Solana | SLIP-10, ed25519 | `m/44'/501'/n'/0'` |
| Stellar | SLIP-10, ed25519 (SEP-5) | `m/44'/148'/n'` |

These are the paths MetaMask, Phantom and Lobstr / Freighter use, so a
phrase moves between them and the embedded wallet. `n` is the account
index, 0 by default; one index is active at a time. BIP-39 passphrases
("25th word") are not offered.

Tests check the BIP-39 reference vectors, BIP-32 test vector 1, SLIP-10
ed25519 test vector 1, SEP-5 tests 1 and 3, and the well-known address of
the `abandon … about` phrase on Ethereum.

## Signing

- **EVM:** `personal_sign` (EIP-191 prefix, keccak-256), EIP-712 typed
  data (hashed by `alloy-dyn-abi`), and EIP-1559 transactions built from
  the `eth_sendTransaction` object (`nonce`, `gas`, both fee fields
  required; `chainId`, if given, must match the account's chain; `from`,
  if given, must be this wallet). Signatures are RFC 6979 with low `s`.
  Legacy (`gasPrice`) transactions are refused. `send: true` submits with
  `eth_sendRawTransaction` to the URL set with `set_rpc_url`.
- **Solana:** message signing (ed25519 over the bytes) and transaction
  signing: the wire transaction is parsed, the wallet's key must be one
  of the message's required signers, and the signature goes in that
  signer's slot. Legacy and v0 messages. `send: true` uses
  `sendTransaction` (Base64).
- **Stellar:** v1 transaction envelopes, signed over
  `SHA-256(SHA-256(passphrase) ‖ ENVELOPE_TYPE_TX ‖ tx)` and returned with
  a decorated signature (the key's last four bytes as the hint). Fee-bump
  and v0 envelopes are refused. SEP-53 message signing. Sending is left
  to `nilk-stellar`'s Horizon client.

## Backup and restore (#65)

- **Create:** 32 bytes from the OS random source (`getrandom`), shown as
  24 English words.
- **Export:** `export_mnemonic()` takes a fresh unlock with its own prompt
  text ("Show your recovery phrase"), even right after a signature.
- **Screen protection:** `secure_screen(true)` sets `FLAG_SECURE` on the
  Android window (no screenshots, no recording, blank in recents). On
  iOS it covers the window with a blur when the app resigns active (the
  app-switcher snapshot) and while the screen is captured or mirrored;
  iOS can't block screenshots. The backup screen must turn it on before
  the phrase is shown and off when it closes.
- **No copy button.** The phrase is never put on the clipboard.
- **Import:** English BIP-39 only; words and checksum are checked, case
  and extra spaces ignored. The phrase is passed as a `Secret<String>`
  and dropped after the entropy is read. Import refuses to overwrite an
  existing wallet: `delete()` first.
- **Clearing fields.** The app must clear the text input after import
  and the text after export. The known leak in the threat model applies:
  debug iOS builds log every property set, so a phrase shown in `Text`
  or typed in `TextInput` reaches the Xcode console. Don't test with a
  real phrase in a debug build until that's fixed.

### OS backup, device transfer, reinstall

| Event | Android | iOS |
|---|---|---|
| OS backup / restore to a new device | Neither key is restored: `nilk-secure-storage`'s own Keystore key is missing, so the record reads as absent, and the wallet's Keystore key is gone too. No wallet: restore from the phrase. (If only the wallet's key were missing, unwraps would fail with `key_missing`.) | `ThisDeviceOnly` items don't restore to another device: no wallet. Restore from the phrase. |
| App uninstalled and reinstalled | Keystore keys and app data are deleted: no wallet. | Keychain items, including the Secure Enclave key and the record, outlive the app: the wallet is still there. Apps that want a clean start on reinstall must `delete()` on first launch. |
| Biometrics changed | Key invalidated (biometric mode). | Key invalidated. |
| Passcode removed | Keystore keys bound to auth are invalidated. | `WhenPasscodeSet` items are deleted. |

In every case the recovery phrase is the only way to move or recover the
wallet. Apps must make users back it up before funding it.

## Threats from #32 that concern keys

| Threat | How it's addressed |
|---|---|
| Keys in logs, errors, panics | Secrets are `Zeroizing` or `Secret`, never formatted; errors carry codes, not data; native code reports error classes or codes only, never messages from the Keystore or Keychain. |
| Signing without the user | `Wallet::sign` needs a `UserAction`; each signature needs a biometric or passcode prompt. TxConfirmSheet approval is the app's job (gap below). |
| Secrets over the plugin channel | Only the data key, during wrap and unwrap; see above. |
| Screenshots and the app switcher | `secure_screen`: `FLAG_SECURE` on Android, a cover on iOS. |
| Stolen phone | Every signature needs biometrics or the passcode; new biometrics invalidate the key. Someone who knows the passcode on a device without biometrics can sign: accepted, and said in the README. |
| Backups and device transfer | Device-only keys; the record is useless elsewhere. |
| Clipboard | No copy of the phrase. |
| Malicious app code | Out of scope: code running in the app can ask the user to sign anything, as with any wallet inside an app. |
| Rooted or jailbroken device, memory readers | Accepted. The hardware key limits an attacker to signing while the user unlocks, but the seed is in app memory during an unlock. |

## Out of scope

- Cloud backup, social recovery, MPC or multi-device wallets.
- BIP-39 passphrases and non-English word lists.
- Hardware wallets.
- Legacy EVM transactions, Stellar fee bumps, Solana durable nonces (no
  special handling; they sign like any transaction).
- Unlock per session (a time window after one prompt). Possible later
  with a Keystore validity window, but not without an outside review.
- Showing what is signed: that is `TxConfirmSheet` and the chain crates'
  summaries.

## Gaps and open questions for review

- **TxConfirmSheet isn't enforced by the connector.** The biometric
  prompt shows the app's text, not the transaction. An app that skips
  the sheet gets signatures the user didn't see decoded. Option: have
  `request` require a token that only an approved sheet produces.
- **Rule 4 wording** (above).
- **Stellar envelope parsing.** The envelope's transaction is found by
  reading the signature list back from the end, not by decoding the
  whole XDR. A tail that looks like a signature list by accident (one in
  2^32) would make the wallet sign the wrong bytes, which the network
  then rejects. Decoding the full XDR would remove it.
- **Android 9 and 10** use per-use biometric authentication only; the
  device-credential mode needs Android 11.
- **Plaintext CBOR buffers** of the plugin channel aren't zeroized.
