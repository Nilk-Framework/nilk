# nilk-ios

The iOS backend for [Nilk](https://nilk.dev): real UIKit views driven through objc2. Everything is gated on `target_os = "ios"`. Not yet run on a device.

`runtime/` holds the Swift side (`AppDelegate`, `SceneDelegate`) and the C header `nilk.h`. It must match this crate's version, so [`cargo-nilk`](https://crates.io/crates/cargo-nilk) copies it from here into the generated Xcode project.

Part of Nilk, an early preview (0.0.x). Apps should depend on the
[`nilk`](https://crates.io/crates/nilk) crate rather than on this one.

License: MIT or Apache-2.0, at your option.
