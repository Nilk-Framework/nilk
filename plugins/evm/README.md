# nilk-evm

EVM chains for [Nilk](https://nilk.dev) apps: balances, ERC-20 reads and
EIP-1559 transactions, sent through the wallet the user connected with
`nilk-web3`.

```rust
nilk_evm::set_rpc_url(ChainId::ETHEREUM, "https://eth.example.com");
nilk_evm::register(); // use_balance now reads eip155 chains

// In a press handler: the transaction is filled in (nonce, gas, fees),
// then the wallet asks the user.
send.send_with(nilk_evm::prepare_transaction(from, TxRequest::transfer(to, parse_units("0.01", 18)?)));
```
