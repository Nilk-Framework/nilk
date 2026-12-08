# nilk-storage

Key-value storage for [Nilk](https://nilk.dev) apps that survives restarts:
SharedPreferences on Android, UserDefaults on iOS. Values are any serde
type.

```rust
nilk_storage::set("theme", &"dark").await?;
let theme: Option<String> = nilk_storage::get("theme").await?;
```

For small values (settings, a token, the last tab); not a database.
