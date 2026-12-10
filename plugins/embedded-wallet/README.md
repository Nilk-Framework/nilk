# nilk-embedded-wallet

**Experimental.** An opt-in wallet for [Nilk](https://nilk.dev) apps whose
keys live on the device, as a `nilk-web3` connector with id `"embedded"`.
It serves EVM chains, Solana and Stellar.

```rust
use nilk_embedded_wallet::{EmbeddedWallet, secure_screen};
use nilk_web3::{ChainId, Wallet};

let embedded = EmbeddedWallet::new();
embedded.set_rpc_url(ChainId::ETHEREUM_SEPOLIA, "https://rpc.example.com");
Wallet::global().add_connector(embedded.clone());

// Backup screen:
secure_screen(true).await?;
let phrase = embedded.export_mnemonic().await?; // asks for Face ID / fingerprint
```

The recovery phrase's entropy is encrypted in Rust with a random data key;
a hardware key (Android Keystore, StrongBox when available; iOS Secure
Enclave) wraps the data key and only unwraps it after the user confirms
with biometrics or the passcode. Every signature asks again.

Needs Android 9 (API 28) or later, or an iPhone (the simulator has no
Secure Enclave). If biometrics change, the hardware key is invalidated and
the wallet can only be restored from its recovery phrase: make sure users
back it up.

On a device without biometrics, the passcode unlocks the wallet (Android
11+ and iOS): anyone who knows it can sign.

Read [the design](../../docs/embedded-wallet-design.md) before shipping it.
