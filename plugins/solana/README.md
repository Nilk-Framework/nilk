# nilk-solana

Solana for [Nilk](https://nilk.dev) apps: SOL and SPL token balances, and
SOL and SPL transfers (legacy or v0 transactions with address lookup
tables), signed and sent by the wallet the user connected with
`nilk-web3`.

```rust
nilk_solana::set_rpc_url(ChainId::SOLANA, "https://api.mainnet-beta.solana.com");
nilk_solana::register(); // use_balance now reads solana chains

// In a press handler:
let client = SolanaClient::for_chain(from.chain())?;
send.send_with(nilk_solana::prepare_sol_transfer(client, from, to, 10_000_000));
```
