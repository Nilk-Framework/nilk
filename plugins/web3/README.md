# nilk-web3

Web3 for [Nilk](https://nilk.dev) apps: chain and account ids (CAIP-2 and
CAIP-10), address checks for EVM, Solana and Stellar, a `Wallet` with
pluggable connectors, and hooks for components.

```rust
use nilk_web3::{ChainId, ConnectRequest, use_sign_message, use_wallet};

let wallet = use_wallet();
let sign = use_sign_message();

Button(label: "Connect", on_pressed: move |_| {
    wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]));
})
// Signing only starts from a press or tap: anywhere else it fails with
// `no_user_action` and never reaches the wallet.
Button(label: "Sign in", on_pressed: move |_| sign.sign("Sign in to Example"))
```

Connectors come from other crates: `nilk-walletconnect` for wallet apps.
Tests use `MockWallet` (feature `mock`), a scripted wallet that approves
or rejects each request.

Key material goes in `Secret`, which can't be printed, logged or
serialized, and is wiped from memory when dropped.
