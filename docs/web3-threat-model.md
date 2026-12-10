# Web3 threat model

Issue #32. This is the reference every pull request labelled
`needs-security-review` is checked against. It covers the crates of the
Web3 epic (#31): `nilk-web3`, `nilk-walletconnect`, `nilk-evm`,
`nilk-solana`, `nilk-stellar`, `nilk-solana-mwa` and
`nilk-embedded-wallet`. Line references were checked on 2026-12-10;
re-check them when the code moves.

## Rules

Each rule can be checked in review. A pull request that breaks one isn't
merged until it's fixed or the rule is changed here first.

1. **No secret in any log, error, panic message or crash report.**
   Secrets are private keys, seed phrases and their entropy, data keys,
   WalletConnect symmetric keys and the client's Ed25519 seed. They are
   held in `nilk_web3::Secret` or `zeroize::Zeroizing` and never formatted.
2. **Every signature needs an explicit user action.** A signing call
   starts only from an event handler (the hooks check this), and for the
   embedded wallet only after `TxConfirmSheet` approval and a biometric
   unlock. Nothing signs from a timer, an effect or a background task.
3. **The embedded wallet is opt-in.** No other crate depends on it, and
   it's marked experimental until it has had an outside review.
4. **Secrets don't cross the plugin channel in clear,** except where a
   platform API needs them (the embedded wallet's wrapped data key, never
   the seed).
5. **Untrusted input is parsed, never executed or trusted for display.**
   Deep links, wallet messages, RPC responses and decoded transactions are
   data. What the user approves is what Rust decoded from the bytes that
   are signed, not a label someone else supplied.

## Assets

| Asset | Where it lives | Crate |
|---|---|---|
| Seed phrase / BIP-39 entropy | Encrypted (XChaCha20-Poly1305) in secure storage; in clear only in Rust memory during an unlock | embedded-wallet |
| Data key | Wrapped by Android Keystore (StrongBox) or the iOS Secure Enclave | embedded-wallet |
| Derived private keys | Rust memory, for one signature, then zeroized | embedded-wallet |
| WalletConnect session keys, client seed | `nilk-secure-storage` (`nilk.walletconnect.state`); wiped when the last session ends | walletconnect |
| Pairing URI (`wc:…symKey=…`) | Shown as a QR code or passed to the wallet app | walletconnect |
| MWA auth token | Secure storage | solana-mwa |
| Signatures and signed transactions | Returned to the app; not secret, but must match what the user approved | all |
| Account addresses, balances | Public, but tie a user to an identity | all |

## Actors

- **The user**, who approves or rejects.
- **The app developer**, trusted to configure the crates but who can make
  mistakes (logging a `SignResponse`, a wrong chain id).
- **Wallet apps** (MetaMask, Phantom, …): trusted with their own keys,
  untrusted as a source of messages to Nilk.
- **The WalletConnect relay**: sees topics and encrypted envelopes, not
  their content. Can drop, delay or replay messages.
- **RPC nodes** (EVM JSON-RPC, Solana RPC, Horizon): can lie about
  balances, simulation results and fees.
- **Other apps on the phone**: can send deep links, read the clipboard
  (on older OS versions), take screenshots through accessibility services.
- **Someone with the phone**, unlocked or not.
- **A developer machine** in debug builds: the hot-reload channel and logs.

## Trust boundaries

1. **Rust ↔ Kotlin/Swift plugin code** (`crates/nilk-core/src/plugin.rs`,
   `crates/nilk-android/runtime/NilkPlugins.kt`,
   `crates/nilk-ios/runtime/NilkPlugins.swift`). Arguments are CBOR. The
   native side is the same app, so trusted, but anything crossing it can
   end up in platform logs if a plugin logs its arguments.
2. **App ↔ wallet app**: deep links out (`nilk-url-launcher`) and back
   (the app's redirect scheme), WalletConnect over the relay, MWA over a
   local WebSocket.
3. **App ↔ RPC node**: HTTPS through `nilk-http` (rustls, platform
   verifier) and WSS to the relay (rustls, webpki roots).
4. **App ↔ OS**: Keystore / Secure Enclave, secure storage, clipboard,
   screenshots, backups.
5. **Phone ↔ developer machine** (debug only): the hot-reload socket and
   `adb logcat` / the Xcode console.

## Threats and mitigations

### Key exposure in logs, errors, panics and crash reports

- `Secret` prints `Secret([redacted])` and has no `Serialize`
  (`plugins/web3/src/secret.rs`). Keys are wrapped in it or in
  `Zeroizing` from the moment they're decoded.
- `Web3Error` messages never include request parameters; the
  WalletConnect client logs errors without the message body
  (`plugins/walletconnect/src/client.rs`, `relay.rs`), and its WebSocket
  errors hide the relay URL, which carries the auth token.
- **Leak today:** debug iOS builds log every property set,
  `op(format_args!("set_prop {node} {name}={value:?}"))` in
  `crates/nilk-ios/src/lib.rs:1470`. A seed phrase shown in a `Text` (the
  backup screen) or typed into a `TextInput` (import) reaches the Xcode
  console. Android's batched `set_prop` path no longer logs values. Fix:
  redact text props for nodes marked sensitive, or drop value logging;
  until then, never test the backup screen with a real seed in a debug
  build.
- Panics: no `unwrap`/`expect` message may include secret data; panic
  messages land in crash reports.
- Crash reporters an app adds can capture memory; zeroizing after use
  narrows the window, it doesn't close it.

### The hot-reload channel and debug logs

`cargo nilk dev` listens on `127.0.0.1` and reaches the phone through
`adb reverse` (`crates/cargo-nilk/src/hot.rs`). It carries code patches,
not app state, but a debug build also streams logs (including the `op:`
logs above) to the developer's machine. Release builds have neither.
Mitigation: secrets never in logs (rule 1); hot reload is debug-only.

### Malicious deep links

Any app or web page can open the app's redirect scheme. Redirects from
wallets carry no data that Nilk trusts: WalletConnect answers arrive over
the relay, encrypted, and MWA answers over its local socket. A deep link
can at most bring the app to the front. The connector's "came back
without answering" check (#49) cancels after a grace period; it can't be
used to approve anything. Apps must not act on query parameters of the
wallet redirect.

### Phishing transactions

A dApp backend, a compromised RPC or a bug can ask the user to sign
something other than what the UI says. Mitigations:

- Rust decodes the exact bytes that will be signed into a `TxSummary`
  (`nilk-evm`, `nilk-solana`, `nilk-stellar`), and `TxConfirmSheet`
  shows that, not a caller-supplied description.
- Warnings (`nilk_web3::summary::Checks`): unlimited approvals,
  approve-all, unknown contracts, chain mismatch with the session, failed
  or missing simulation, Stellar account takeover (signers, thresholds,
  master weight), irreversible operations (account merge, trustline
  removal).
- Danger warnings require ticking "I understand the risks" before
  Approve works; Approve is never focused by default.
- External wallets show their own confirmation as well.

Gaps: calls to unknown contracts are shown by selector only; typed data
(EIP-712) is shown as JSON; Solana address-lookup-table accounts can't be
resolved offline.

### RPC spoofing

A malicious or compromised node can report fake balances, a successful
simulation of a transaction that will fail, or low fees. Simulation is a
hint, not a guarantee, and the sheet says "should go through", not "will".
Use HTTPS endpoints the app trusts (`set_rpc_url`); TLS goes through
rustls with platform or webpki roots. Nothing signs because an RPC said
so.

### The WalletConnect relay

The relay sees which topics talk and when, not what they say:
envelopes are ChaCha20-Poly1305 with keys from an X25519 exchange the
relay never sees. A relay could replay a message; JSON-RPC ids are
unique and answered once, and a response to an unknown id is dropped.
The pairing URI holds the pairing key: anyone who scans it before the
wallet does can answer the proposal, so the QR code is shown only while
connecting and the pairing expires after five minutes.

### Clipboard

Addresses copied to the clipboard can be read by other apps on older OS
versions, and clipboard-hijacking malware swaps them. Nilk never copies
seeds to the clipboard; the embedded wallet's backup screen has no copy
button. Apps that copy addresses should show the address again where it's
pasted.

### Screenshots and the app switcher

The embedded wallet's backup screen sets `FLAG_SECURE` on Android (no
screenshots, blank in recents) and hides its content when the iOS app
goes inactive (the app-switcher snapshot). Exporting the phrase takes a
fresh biometric unlock.

### Stolen or shared phone

Embedded-wallet keys are unwrapped only after a biometric check per
signature, and the Keystore key is invalidated when a new fingerprint or
face is enrolled. WalletConnect sessions persist (they're not keys: the
wallet app still confirms each request); disconnect wipes them.

### Backups and device transfer

`nilk-secure-storage` encrypts with an Android Keystore key that never
leaves the device (a copy restored from a backup can't be decrypted and
reads as absent), and uses the iOS Keychain with
`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`, so the secrets don't
restore onto another device. The user's seed phrase
is the only way to move an embedded wallet.

## Where to look, per crate

| Crate | What to review |
|---|---|
| `nilk-web3` | `Secret`, `Web3Error` messages, the hooks' event-handler check, `summary` warnings, `TxConfirmSheet` gating |
| `nilk-walletconnect` | `crypto.rs` (key agreement, envelopes), what `client.rs` logs and stores, `store.rs` wipe on disconnect, deep-link handling in `connector.rs` |
| `nilk-evm`, `nilk-solana`, `nilk-stellar` | Decoders show what's signed; unknown input is labelled unknown, never guessed |
| `nilk-solana-mwa` | Auth token storage; nothing logged from MWA responses |
| `nilk-embedded-wallet` | Zeroization, the key store wrap/unwrap, biometric gating, `FLAG_SECURE`, no seed over the channel |

## Review checklist (`needs-security-review`)

- [ ] No new `Debug`, `Display`, `Serialize` or log line can print a
      secret; new secret fields are `Secret` or `Zeroizing`.
- [ ] No new error message includes request parameters, keys, URIs with
      `symKey`, relay tokens or RPC URLs with API keys.
- [ ] No `unwrap`/`expect`/`panic!` message formats secret data.
- [ ] Every new signing path starts from a user action and, for the
      embedded wallet, passes through `TxConfirmSheet` and a biometric
      unlock.
- [ ] What the user is shown is decoded from the signed bytes.
- [ ] New transaction kinds are decoded or shown as unknown, and the
      warning list was checked against this document.
- [ ] Deep-link handlers don't act on parameters.
- [ ] Native plugin code doesn't log its arguments.
- [ ] New dependencies are in `docs/web3-dependencies.md`, pass
      `cargo deny`, and are pure Rust where they touch keys.
- [ ] Secrets in memory are zeroized after use.
- [ ] Tests cover the failure path (rejected, cancelled, tampered).
