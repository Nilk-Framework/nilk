# Contributing to Nilk

Thanks for helping build Nilk, a Rust framework for mobile apps that
renders real Android and iOS widgets. This guide covers how to pick up
work, set up your machine, and get a pull request merged.

Everyone taking part is expected to follow the
[code of conduct](CODE_OF_CONDUCT.md). Questions and ideas are welcome in
[Discussions](https://github.com/Nilk-Framework/nilk/discussions).

## Pick something to work on

1. Browse the [open issues](https://github.com/Nilk-Framework/nilk/issues).
   Good starting points are labelled
   [`good first issue`](https://github.com/Nilk-Framework/nilk/labels/good%20first%20issue),
   and issues where we'd most like help are labelled
   [`help wanted`](https://github.com/Nilk-Framework/nilk/labels/help%20wanted).
   An issue with no assignee is free to take.
2. **Comment on the issue before you start**, so two people don't build the
   same thing. A maintainer will confirm. If someone already commented and
   nothing has happened for two weeks, ask whether you can take it over.
3. Check the issue's **Blocked by** line. Start on blocked work only once
   its blockers are merged, or agree on a plan in the issue first.

Labels that change how you work:

| Label | What it means for you |
|---|---|
| `needs-design` | Agree on the API or design in the issue's comments **before** writing the PR. Public API changes are always discussed first. |
| `needs-security-review` | The change touches keys, signing, sessions or secrets. A maintainer reviews it against the threat model; expect more review rounds. |
| `area:*`, `android`, `ios`, `navigation` | Which part of the code the issue is about. |
| `difficulty:easy` / `medium` / `hard` | A rough size estimate. |

Found a bug or have an idea that isn't an issue yet? Open an issue first
for anything bigger than a small fix, so we can agree on the approach.

## Set up

### Everyone

- **Rust:** install it with [rustup](https://rustup.rs). The repo pins
  Rust **1.100** and the four mobile targets in `rust-toolchain.toml`;
  rustup installs them on the first `cargo` command.
- **Check your setup:** `cargo run -p cargo-nilk -- nilk doctor` lists
  what's missing for Android and iOS builds, and how to install it.

Most work needs nothing else: the whole framework runs on your computer
against a **mock backend** (`nilk-test`), so `cargo test` covers the core,
the widgets, the macros and the plugins' Rust side.

### Android (Linux, macOS or Windows)

- JDK 17 or newer.
- The Android SDK with platform `android-36` (through `ANDROID_HOME`, or
  Android Studio's default location).
- An NDK, for example `sdkmanager "ndk;27.1.12297006"`.
- A device with USB debugging, or an emulator. Xiaomi, Redmi and POCO
  phones also need **Developer options → Install via USB**.

### iOS (macOS only)

- Xcode 16 or later, a Mac with Apple silicon, and `brew install xcodegen`.
- No Mac? You can still type-check the iOS backend:
  `cargo clippy --target aarch64-apple-ios -p nilk-counter --no-default-features`.
  CI builds the Swift side on every pull request.

### Docs site

The docs at [docs.nilk.dev](https://docs.nilk.dev) live in `site/`
(Next.js and MDX, pages in `site/src/docs/`). You need Node 24 and pnpm 10:

```sh
cd site
pnpm install
pnpm dev      # http://localhost:3000
```

## Find your way around

| Path | What's there |
|---|---|
| `crates/nilk-core` | The runtime: widgets, signals and hooks, layout, the `Backend` trait, navigation, the plugin channel |
| `crates/nilk` | The public crate apps depend on (re-exports and the prelude) |
| `crates/nilk-macros`, `crates/nilk-syntax` | `#[component]`, `ui!` (Flutter style) and `rsx!` (React Native style) |
| `crates/nilk-android` | Android backend: Rust over JNI, plus the Kotlin runtime in `runtime/` |
| `crates/nilk-ios` | iOS backend: Rust over UIKit (objc2), plus the Swift runtime in `runtime/` |
| `crates/nilk-test` | The mock backend and `TestApp`, for tests on your computer |
| `crates/cargo-nilk` | The CLI: `cargo nilk new`, `build`, `run`, `doctor`, `plugin new`; app and plugin templates |
| `crates/nilk-hot` | Hot reload's patch format |
| `plugins/` | First-party plugins (Rust API, Kotlin side, Swift side, tests) |
| `examples/` | Example apps; `examples/plugins` uses every first-party plugin |
| `site/` | The website and docs |
| `editors/vscode` | The VS Code extension: highlighting for `ui!`, `rsx!` and `StyleSheet!`, and snippets. Update its grammar and tests when macro syntax changes (`npm test`) |

Every API works in three forms: builders, `ui!` and `rsx!`. A new widget or
hook needs all three, with a test or a docs example for each.

## Build, run and test

```sh
cargo test --workspace                     # all tests, on your computer
cargo nilk run android --app examples/todo # on a device or emulator
cargo nilk run ios --app examples/todo     # on the booted simulator (macOS)
```

Until you install the CLI (`cargo install --path crates/cargo-nilk`),
spell `cargo nilk …` as `cargo run -p cargo-nilk -- nilk …`.

Before you push, run what CI runs:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo clippy --target aarch64-linux-android -p nilk-todo -- -D warnings
cargo clippy --target aarch64-apple-ios -p nilk-todo --no-default-features -- -D warnings
```

If you changed `ui!` or `rsx!`, also run the hot-reload variants:

```sh
cargo clippy --workspace --all-targets --features nilk/hot-reload -- -D warnings
NILK_HOT_IDENTITY=1 cargo test --workspace --features nilk/hot-reload
```

If you changed `crates/nilk-android` or the Android side of `cargo-nilk`,
tap through an app on a device or an emulator, as CI does (`--abi x86_64`
for an emulator). It needs `adb` and Python 3:

```sh
cargo nilk build android --app examples/notes --abi arm64-v8a
python3 scripts/android-smoke.py target/nilk/nilk-notes/android/app/build/outputs/apk/debug/app-debug.apk
```

It reinstalls the notes example, and leaves the log and a screenshot of each
step in `target/android-smoke`.

If you changed `nilk-evm`, `nilk-solana` or `nilk-stellar`, run their
tests against local chains too. It needs
[anvil](https://book.getfoundry.sh/getting-started/installation),
[solana-test-validator](https://docs.anza.xyz/cli/install) and Docker:

```sh
scripts/web3-local-chains.sh test   # start the chains, run the tests, stop them
```

`scripts/web3-local-chains.sh up` starts them and prints the variables
(`NILK_EVM_RPC`, `NILK_SOLANA_RPC`, `NILK_HORIZON_URL`) for running single
tests with `cargo test … -- --ignored`; `down` stops them.

### Tests we expect

- **Rust changes:** tests on the mock backend (`crates/nilk/tests/`, or the
  crate's own `tests/`). `TestApp` lets you press buttons, type text, go
  back and inspect the native tree.
- **Kotlin or Swift changes:** say in the pull request what you ran it on
  (device or emulator, OS version) and what you checked. Screenshots or a
  short recording help.
- **Docs:** every code sample should compile; the easiest proof is copying
  it into a test.

## Make a pull request

1. Fork the repo (or create a branch, if you have write access), and
   branch from `main`.
2. Keep one issue per pull request. If a change grows, split it.
3. Write a clear title and description: what changed, why, how you tested
   it, and `Closes #<issue>`.
4. CI must pass: **Rust** (fmt, clippy, tests), **Android** (APK builds),
   **iOS** (Swift compiled for the simulator) and **Site** (docs build).
   `main` is protected, so these are required. If the iOS job is cancelled
   with "not acquired by Runner", GitHub had no free macOS runner: ask a
   maintainer to re-run it.
5. A maintainer reviews and merges. Please respond to review comments with
   new commits rather than force-pushing, so the review is easy to follow.

### Style

- `cargo fmt` formats Rust; clippy runs with `-D warnings`.
- Public items have doc comments, with an example where it helps.
- Comments explain why, not what.
- Commit messages: a short summary line in the imperative ("Add tab
  icons"), then details if needed.
- No `unwrap()` on anything a user's app or a platform can make fail;
  return an error or log it.

### Security-sensitive code

For anything labelled `needs-security-review`:

- Never log, print or put in an error message any key, seed phrase, token,
  session secret or text a user typed into a secret field. That includes
  `Debug` output and panic messages.
- Every signature needs an explicit user action.
- Say in the pull request what you did to keep secrets out of logs, and how
  you checked.

## Reporting a security problem

Please **don't open a public issue** for a vulnerability. Use
[GitHub's private reporting](https://github.com/Nilk-Framework/nilk/security/advisories/new)
(the repository's **Security** tab → **Report a vulnerability**), and we'll
reply there.

## License

Nilk is dual-licensed under [MIT](LICENSE-MIT) or
[Apache 2.0](LICENSE-APACHE). Unless you say otherwise, any contribution you
submit is licensed the same way, with no additional terms.
