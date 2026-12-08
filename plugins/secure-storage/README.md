# nilk-secure-storage

Storage for secrets in [Nilk](https://nilk.dev) apps: values are encrypted
with a key in the Android Keystore, or kept in the iOS Keychain. Values are
any serde type; the API is the same as nilk-storage's.

```rust
nilk_secure_storage::set("token", &token).await?;
let token: Option<String> = nilk_secure_storage::get("token").await?;
```

Values can only be read on the device that stored them. On iOS, Keychain
items outlive the app: they are still there after it is deleted and
installed again.
