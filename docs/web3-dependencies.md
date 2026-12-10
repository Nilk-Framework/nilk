# Web3 dependencies: research report

Issue #33. Checked on 2026-12-10. Versions are the latest stable releases
on that date; "maintained" means a release in the last six months.

Nilk is `MIT OR Apache-2.0`. Every dependency below is under a license
`deny.toml` allows, and `cargo deny check` runs on every pull request.

## How the Rust crates were checked

Each recommended crate is a dependency of a workspace crate, so CI builds
it for Android in the **Android** job (`cargo nilk build android`) and
`cargo clippy --target aarch64-linux-android` builds it locally:

```sh
NDK=$ANDROID_HOME/ndk/27.1.12297006/toolchains/llvm/prebuilt/linux-x86_64/bin
CC_aarch64_linux_android=$NDK/aarch64-linux-android24-clang \
AR_aarch64_linux_android=$NDK/llvm-ar \
cargo clippy --target aarch64-linux-android \
  -p nilk-evm -p nilk-solana -p nilk-stellar -p nilk-embedded-wallet
```

For iOS, `cargo clippy --target aarch64-apple-ios -p <crate>` on a Mac
(crates with C code, such as `ring` through `nilk-http`, need Xcode's
compiler).

## Native SDKs

| SDK | Version | License | Maintained | Min. platform | Notes |
|---|---|---|---|---|---|
| [Reown Kotlin](https://github.com/reown-com/reown-kotlin) `com.reown:android-bom`, `android-core`, `sign` | 1.6.18 (2026-11-26) | WalletConnect Community License | Yes | Android API 23 | **Not used**, see below |
| [Reown Swift](https://github.com/reown-com/reown-swift) `ReownSign` (`WalletConnectSign`) | 2.4.1 | WalletConnect Community License | Yes | iOS 13 | **Not used**, see below |
| [Solana Mobile Wallet Adapter](https://github.com/solana-mobile/mobile-wallet-adapter) `com.solanamobile:mobile-wallet-adapter-clientlib` | 2.2.1 (2026-11-09) | Apache-2.0 | Yes | Android API 23 | Maven Central |
| Android `BiometricPrompt` (`android.hardware.biometrics`) | platform | — | — | API 28 | No library needed |
| Android Keystore / StrongBox | platform | — | — | API 23 / 28 | |
| iOS `LocalAuthentication`, Secure Enclave (`SecKey`) | platform | — | — | iOS 13 | |

### Reown SDKs: why Nilk doesn't use them

Since 2025-08-20 Reown's Kotlin and Swift SDKs are under the
**WalletConnect Community License**, not Apache-2.0. It's free up to
500 monthly active users or 2.5 million relay RPC calls a month; above
that, an app needs a commercial license from Reown. A framework can't
put that condition on every app built with it, and `deny.toml` wouldn't
accept it either.

**Decision:** `nilk-walletconnect` implements the WalletConnect v2 Sign
protocol in Rust (`RustBackend`). The protocol itself is an open
specification; the code is Nilk's, under `MIT OR Apache-2.0`. What it
needs:

- X25519 key agreement and HKDF-SHA256 for the session key,
  ChaCha20-Poly1305 for the envelopes, SHA-256 for topics.
- An Ed25519 key that signs the relay's JWT (`did:key`).
- A WebSocket to `wss://relay.walletconnect.org`, over `rustls` with the
  same `ring` provider and webpki roots as `nilk-http`.

Apps still need a project id from the WalletConnect (Reown) dashboard to
use the relay, which is a service with its own terms of use. Other gains:
no native code, nothing added to the APK beyond the Rust, and the same
code on Android, iOS and desktop.

### Solana MWA and `NilkActivity`

**Answer: yes, MWA works with a plain `android.app.Activity`.**
`clientlib-ktx`'s `MobileWalletAdapter` needs an `ActivityResultSender`,
which needs a `ComponentActivity`. The lower-level `clientlib` doesn't: a
`LocalAssociationScenario` opens a local WebSocket, and
`LocalAssociationIntentCreator.createAssociationIntent` builds the intent
that starts the wallet with plain `startActivity`. The wallet talks back
over the socket, not through an activity result, so `NilkActivity` needs
no changes. `nilk-solana-mwa` uses `clientlib` only.

## Rust crates

| Area | Crate | Version | License | Recommendation |
|---|---|---|---|---|
| EVM types, ABI | `alloy-primitives`, `alloy-sol-types` | 1.7.3 | MIT OR Apache-2.0 | **Use** (in `nilk-evm`) |
| EIP-712 hashing | `alloy-dyn-abi` (`eip712`) | 1.7.3 | MIT OR Apache-2.0 | **Use** (embedded wallet) |
| RLP | `alloy-rlp` | latest | MIT OR Apache-2.0 | **Use** (embedded wallet) |
| EVM signers | `alloy-signer-local` | 2.8.0 | MIT OR Apache-2.0 | Don't: pulls `alloy-consensus` and a provider stack; signing is a few lines over `k256` |
| secp256k1 | `k256` | 0.14.0 | Apache-2.0 OR MIT | **Use**: pure Rust; 0.14 uses `crypto-bigint` 0.7, which has the fix for RUSTSEC-2026-0387 |
| secp256k1 | `secp256k1` (libsecp256k1) | 0.29 | CC0-1.0 | Don't: C code to cross-compile for every target, for no gain here |
| ed25519 | `ed25519-dalek` | 3.0.0 | BSD-3-Clause | **Use**: uses `curve25519-dalek` 5, like `nilk-solana` |
| BIP-39 | `bip39` | 3.0.0 | CC0-1.0 | **Use** (English word list only) |
| KDF / MAC | `pbkdf2`, `hmac`, `sha2` | 0.13 / 0.13 / 0.11 | MIT OR Apache-2.0 | **Use** |
| Encryption | `chacha20poly1305` | 0.11.0 | Apache-2.0 OR MIT | **Use**: XChaCha20-Poly1305 for the seed |
| Memory | `zeroize` | 1.9.2 | Apache-2.0 OR MIT | **Use** |
| Solana SDK | `solana-sdk` | 5.0.0 | Apache-2.0 | Don't: large, and most of it is for validators and programs |
| Solana split crates | `solana-pubkey` 4.4, `solana-transaction` 6.0, `solana-rpc-client` 4.5 | | Apache-2.0 | Don't, for now: `solana-rpc-client` brings `reqwest` and a blocking client; `nilk-solana`'s own encoder is about 400 lines with tests |
| Stellar XDR | `stellar-xdr` | 30.0.0 | Apache-2.0 | Don't, for now: 1.4 MB of generated code for the handful of operations wallets use. Revisit for Soroban |
| Stellar strkey | `stellar-strkey` | 1.0.1 | Apache-2.0 | Don't: `nilk-web3::address::stellar` covers G, M and S keys |
| Stellar RPC | `stellar-rpc-client` | 30.0.0 | Apache-2.0 | Don't: Soroban RPC, out of scope; Horizon over `nilk-http` instead |
| X25519 | `x25519-dalek` | 3.0 | BSD-3-Clause | **Use** (WalletConnect key agreement) |
| HKDF | `hkdf` | 0.13 | MIT OR Apache-2.0 | **Use** (WalletConnect session keys) |
| WebSocket | `tokio-tungstenite` | 0.30 | MIT | **Use** (WalletConnect relay), with `rustls` |

### TLS

Every HTTP call goes through `nilk-http`, which uses `reqwest` with
`rustls` and the platform verifier. No OpenSSL (`deny.toml` bans
`openssl-sys`).

## Recommendations

- **WalletConnect:** a pure-Rust v2 client in `nilk-walletconnect`, not
  Reown's SDKs, whose license needs a commercial agreement above 500
  monthly users.
- **Solana on Android:** MWA `clientlib`, without `-ktx`, so
  `NilkActivity` stays a plain `Activity`.
- **Solana and Stellar encoding:** keep `nilk-solana`'s and
  `nilk-stellar`'s own encoders. They're small, tested against fixed
  vectors, and keep binaries small. Switch to `stellar-xdr` if Soroban
  support is added.
- **Embedded wallet crypto:** `k256` 0.14, `ed25519-dalek` 3, `bip39`,
  `hmac`/`sha2`/`pbkdf2` and `chacha20poly1305`, all pure Rust, so the
  same code builds for every target without a C toolchain.
