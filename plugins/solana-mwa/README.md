# nilk-solana-mwa

Solana Mobile Wallet Adapter for [Nilk](https://nilk.dev) apps: a
`nilk-web3` connector (id `"solana-mwa"`) for Solana wallets on Android,
such as Phantom and Solflare.

```rust
Wallet::global().add_connector(nilk_solana_mwa::SolanaMwa::new());
wallet.connect("solana-mwa", ConnectRequest::new([ChainId::SOLANA]));
```

The wallet's auth token is kept in `nilk-secure-storage` and never logged.
MWA is Android-only; with the `walletconnect` feature, `SolanaWallet` (id
`"solana"`) uses MWA on Android and WalletConnect on iOS.
