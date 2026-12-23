# nilk-network

Whether a [Nilk](https://nilk.dev) app is online, and over Wi-Fi, cellular or a metered connection, as it changes.

```rust
let online: bool = nilk_network::use_online();
let status = nilk_network::use_network(); // online, connection, metered
```

On Android it adds the `ACCESS_NETWORK_STATE` permission, which the system grants without asking. `nilk-query` uses it to pause fetches and mutations while offline and to refetch when the device reconnects.
