# nilk-android

The Android backend for [Nilk](https://nilk.dev): real `android.view` widgets driven over JNI. Everything is gated on `target_os = "android"`.

`runtime/` holds the Kotlin side (`NilkActivity`, `NilkView`, ...). It must match this crate's version, so [`cargo-nilk`](https://crates.io/crates/cargo-nilk) copies it from here into the generated Gradle project.

Part of Nilk, an early preview (0.0.x). Apps should depend on the
[`nilk`](https://crates.io/crates/nilk) crate rather than on this one.

License: MIT or Apache-2.0, at your option.
