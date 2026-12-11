# cargo-nilk

Create, build and run [Nilk](https://nilk.dev) apps on Android and iOS.

```sh
cargo install cargo-nilk
cargo nilk new my_app        # a counter app, with a test
cd my_app
cargo test                   # runs it on the mock backend
cargo nilk run android       # builds, installs and launches; shows its log
cargo nilk doctor            # says what is missing, and how to install it
```

| Command | |
|---|---|
| `cargo nilk run android` | Builds only the connected device's ABI, installs, launches, and shows the app's log. Debug builds then watch the sources: edits in `ui!` / `rsx!` blocks hot reload, other edits rebuild (`--no-watch` to skip). `--device <serial>` picks one of several devices. |
| `cargo nilk build android` | Builds an APK (`--abi arm64-v8a,x86_64,armeabi-v7a,x86`). |
| `cargo nilk run ios` | macOS: builds for the simulator, installs and launches on the booted one. |
| `cargo nilk build ios` | macOS: generates an Xcode project to run on an iPhone. |

Add `--release` for an optimized build (Android release APKs are
debug-signed for now) and `--app <dir>` to build an app other than the one
in the current directory.

An app is a library crate with a `Nilk.toml` next to its `Cargo.toml`:

```toml
[app]
name = "My App"              # shown under the icon
id = "com.example.my_app"    # Android applicationId; iOS bundle id with _ as -
version = "0.1.0"
build = 1                    # versionCode / CFBundleVersion

[android]
min_sdk = 24

[ios]
deployment_target = "15.0"
team_id = ""                 # for running on an iPhone
```

There are no Gradle or Xcode files to maintain: each build generates them
into `target/nilk/`, with the Kotlin and Swift shell taken from the
`nilk-android` and `nilk-ios` crates the app depends on, so the native
side always matches the Rust side.

**Needs:** Rust 1.100+ with the Android targets (`rustup target add
aarch64-linux-android x86_64-linux-android`), the Android SDK and an NDK,
and JDK 17+. `cargo-ndk` is not needed. iOS needs macOS with Xcode and
XcodeGen. The iOS commands have not been run on a Mac yet.

Part of Nilk, an early preview (0.0.x).

License: MIT or Apache-2.0, at your option.
