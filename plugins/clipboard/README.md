# nilk-clipboard

Copy and paste text in [Nilk](https://nilk.dev) apps.

```rust
nilk_clipboard::set_text("Copied!").await?;
let text: Option<String> = nilk_clipboard::get_text().await?;
```
