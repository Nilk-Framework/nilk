# nilk-walletconnect

WalletConnect for [Nilk](https://nilk.dev) apps: a `nilk-web3` connector
that reaches wallet apps (MetaMask, Phantom, ...) through WalletConnect v2.

```rust
use nilk_web3::{Wallet, Web3Config};
use nilk_walletconnect::{WalletConnect, wallet};

Web3Config::new("Example", "example").install()?;
let connector = WalletConnect::new("<WalletConnect project id>");
connector.set_wallet_app(wallet("metamask")); // or None, to show a QR code
Wallet::global().add_connector(connector);
```

The protocol runs in Rust (`RustBackend`): no Reown SDK and no native
code. Sessions are kept in `nilk-secure-storage` and wiped on disconnect.
The relay needs a project id from the WalletConnect (Reown) dashboard.
