# nilk-query

Data fetching for [Nilk](https://nilk.dev) apps, in the style of TanStack
Query. Queries are cached by key and shared between components, kept fresh,
retried when they fail, invalidated after a change, and paged for long
lists. Mutations send
changes, with callbacks for invalidation and optimistic updates.

```rust
let notes = use_query("notes", |_| async {
    nilk_http::get(API).send().await?.error_for_status()?.json::<Vec<Note>>()
});

let add = use_mutation_with(
    mutation_options(|note: NewNote| async move {
        nilk_http::post(API).json(&note).send().await?.error_for_status()?.json::<Note>()
    })
    .on_success(move |_, _, _| client.invalidate("notes")),
);
```

The fetch is any future, so the cache works with `nilk-http`, plugin calls
or RPCs alike. Pure Rust, no native code. See the
[docs](https://nilk.dev/docs/plugins/query).
