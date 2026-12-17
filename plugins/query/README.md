# nilk-query

Data fetching for [Nilk](https://nilk.dev) apps, in the style of TanStack
Query. Queries are cached by key and shared between components, kept fresh,
retried when they fail, and invalidated after a change.

```rust
let notes = use_query("notes", |_| async {
    nilk_http::get(API).send().await?.error_for_status()?.json::<Vec<Note>>()
});

// After adding a note:
client.invalidate("notes");
```

The fetch is any future, so the cache works with `nilk-http`, plugin calls
or RPCs alike. Pure Rust, no native code. See the
[docs](https://nilk.dev/docs/plugins/query).
