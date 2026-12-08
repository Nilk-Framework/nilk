# nilk-http

An HTTP client for [Nilk](https://nilk.dev) apps. Requests run on Nilk's
task pool; TLS is rustls with the Mozilla roots, the same everywhere.

```rust
let notes: Vec<Note> = nilk_http::get("https://example.com/notes")
    .send()
    .await?
    .error_for_status()?
    .json()?;
```

No native code: it is a plain crate, and Android's INTERNET permission is
already in every Nilk app.
