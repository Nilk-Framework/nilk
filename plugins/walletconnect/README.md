# nilk-walletconnect

WalletConnect for [Nilk](https://nilk.dev) apps: a `nilk-web3` connector
that reaches wallet apps (MetaMask, Phantom, ...) through WalletConnect.

```rust
use nilk_web3::{Wallet, Web3Config};
use nilk_walletconnect::WalletConnect;

Web3Config::new("Example", "example").install()?;
Wallet::global().add_connector(WalletConnect::new("<Reown project id>"));
```

The protocol runs in Reown's Kotlin and Swift SDKs, behind the
`WalletConnectBackend` trait; the crate docs describe the
`nilk.walletconnect` channel between them and Rust. The native sides
are not written yet, so on a phone every call fails with `unimplemented`.
