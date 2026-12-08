# {{crate_name}}

A [Nilk](https://nilk.dev) plugin.

- `src/lib.rs`: the Rust API, async functions over the `{{channel}}` channel.
- `android/{{class}}.kt`: the Android side (Kotlin).
- `ios/{{class}}.swift`: the iOS side (Swift).
- `tests/`: tests against a mock of the native side (`cargo test`).

Add it to an app's `[dependencies]` and `cargo nilk run` builds the native
code in: nothing to set up by hand. `[package.metadata.nilk.plugin]` in
`Cargo.toml` says how: the native classes, and any Gradle dependencies,
Android permissions, iOS frameworks and Info.plist entries they need.

Values cross between Rust and native code as CBOR. In Kotlin they are
`Map`, `List`, `String`, `Long`, `Double`, `Boolean`, `ByteArray` and
`null`; in Swift `[String: Any?]`, `[Any?]`, `String`, `Int64`, `Double`,
`Bool`, `Data` and `nil`. A Rust struct is a map of its fields.
