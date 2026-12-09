# nilk-stellar

Stellar for [Nilk](https://nilk.dev) apps: accounts and balances from
Horizon, and payments, trustlines and new accounts, signed by the wallet
the user connected with `nilk-web3` and submitted to Horizon.

```rust
nilk_stellar::set_horizon_url(ChainId::STELLAR, "https://horizon.stellar.org");
nilk_stellar::register(); // use_balance now reads stellar chains

// In a press handler:
let Some(action) = UserAction::current() else { return };
let client = HorizonClient::for_chain(from.chain())?;
let payment = nilk_stellar::prepare_payment(client.clone(), from, to, StellarAsset::Native, parse_amount("10")?);
spawn_then(nilk_stellar::sign_and_submit(&wallet, action, client, payment), |result| { /* .. */ });
```

Every transaction is checked against the network's passphrase before it
is built and before it is submitted, so a testnet signature never goes to
the public network.
