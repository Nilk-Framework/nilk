# Nilk

A mobile UI framework written in Rust. Apps are written in Rust and render
real native widgets: UIKit on iOS and Android Views on Android.

**Documentation: [docs.nilk.dev](https://docs.nilk.dev)** — guides, every
widget and plugin, and moving from Flutter or React Native.

```
crates/nilk           facade: `use nilk::prelude::*;`
crates/nilk-core      reactive system, components/hooks, virtual tree, diff, scheduler, Backend trait
crates/nilk-macros    ui!, rsx!, StyleSheet!, text! and #[component] (code generation)
crates/nilk-syntax    ui! and rsx! syntax tree + parsers, and the hot reload diff
crates/nilk-hot       hot reload patch format, shared by the app and the CLI
crates/nilk-test      MockBackend that records operations, TestApp harness
crates/nilk-android   Backend over JNI (jni 0.21)
crates/nilk-ios       Backend over UIKit (objc2 0.6 / objc2-ui-kit 0.3)
crates/cargo-nilk     the CLI: cargo nilk new / build / run / doctor
examples/counter      Phase 2 demo (default app)
examples/hello        Phase 1 demo, now a Phase 3 gallery (text, decoration, Stack, Wrap)
examples/login        Phase 3 demo: TextField, GestureDetector, Image.asset
examples/feed         Phase 3 demo: 1,000-post virtualized ListView, Image.network
examples/query-feed   nilk-query: infinite feed, optimistic likes, use_queries
examples/todo         rsx! demo: View, TextInput, FlatList, StyleSheet!
```

The Kotlin shell (`NilkActivity`, `NilkView`, `NilkWidgets`) ships inside
`crates/nilk-android/runtime`, and the Swift one (`AppDelegate`,
`SceneDelegate`, `nilk.h`) inside `crates/nilk-ios/runtime`.

## Getting started

```sh
cargo install cargo-nilk
cargo nilk new my_app        # a counter app, with a test
cd my_app
cargo test                   # runs it on the mock backend
cargo nilk run android       # builds, installs and launches; shows its log
cargo nilk doctor            # says what is missing, and how to install it
```

An app is a library crate with a `Nilk.toml` next to its `Cargo.toml`:

```toml
[app]
name = "My App"              # shown under the icon
id = "com.example.my_app"    # Android applicationId; iOS bundle id with _ as -
version = "0.1.0"
build = 1                    # versionCode / CFBundleVersion

[android]
min_sdk = 24
permissions = []             # <uses-permission>s, like "android.permission.CAMERA"

[ios]
deployment_target = "15.0"
team_id = ""                 # for running on an iPhone
info = {}                    # Info.plist entries, like NSCameraUsageDescription
```

There are no Gradle or Xcode files to maintain. Each build generates them
into `target/nilk/<crate>/{android,ios}`, with the Kotlin and Swift shell
taken from the `nilk-android` / `nilk-ios` crates the app depends on, so
the native side always matches the Rust side. Files that didn't change are
not rewritten, so Gradle and Xcode stay incremental.

| Command | |
|---|---|
| `cargo nilk run android` | Builds only the connected device's ABI, installs, launches, then shows the app's log (`--no-logs` to skip). Debug builds then watch for edits and [hot reload](#hot-reload) (`--no-watch` to skip). `--device <serial>` picks one of several. |
| `cargo nilk build android` | Builds an APK for arm64-v8a and x86_64 (`--abi arm64-v8a,x86_64,armeabi-v7a,x86`). |
| `cargo nilk run ios` | macOS: builds for the simulator, installs and launches on the booted one. |
| `cargo nilk build ios` | macOS: builds for device and simulator and generates an Xcode project to open (to run on an iPhone). |
| `--release` | Optimized build. Android release APKs are debug-signed for now. |
| `--app <dir>` | The app to build (default: the nearest directory with a `Nilk.toml`). |

`cargo nilk new --nilk-path <checkout>` depends on a local Nilk checkout
instead of crates.io. The examples in this repo each have a `Nilk.toml`:
`cargo nilk run android --app examples/todo`. Inside the repo, run the CLI
with `cargo run -p cargo-nilk -- nilk run android --app examples/todo`.

## Navigation

A `Navigator` is a stack of screens. Routes are your own type, usually an
enum, so a screen can't be pushed with the wrong parameters:

```rust
#[derive(Clone, PartialEq)]
enum Route { List, Edit(u32) }

#[component]
fn App() -> Widget {
    ui! {
        Navigator(initial: Route::List, builder: |route: &Route| match route {
            Route::List => ui! { NoteList() },
            Route::Edit(id) => ui! { Editor(id: *id) },
        })
    }
}

#[component]
fn NoteList() -> Widget {
    let nav = use_navigator::<Route>();
    ui! { Button(label: "Open", on_pressed: move |_| nav.push(Route::Edit(1))) }
}
```

- `use_navigator::<R>()` finds the nearest navigator with routes `R`:
  `push`, `pop`, `can_pop`, `replace`, `pop_to_root`, `routes`, `current`.
  Navigators nest (tabs inside a stack, say).
- Every screen on the stack stays mounted, keeping its state (signals,
  scroll positions, text fields); only the top one is shown, so going back
  shows the screen as it was, without rebuilding it.
- Android's back button and gesture pop the innermost navigator that can
  pop; with nothing to pop, the app goes to the background as usual.
  `use_back_handler(|| ..)` lets a screen act first: return `true` to keep
  it from popping (to ask before discarding a form, say). Handlers of
  screens that aren't shown don't run.
- In `rsx!`: `<Navigator initial={Route::List} builder={|route: &Route| ..} />`.

`provide_context(value)` makes a value available to every component below
(`use_context::<T>()` reads it, or `None`); provide signals for values that
change. Navigators are found this way.

Screens are the platform's own, with its transitions, Android's predictive
back and iOS's swipe back. See the
[navigation docs](https://docs.nilk.dev/navigation) for results,
modals, headers, tabs, deep links and saved stacks.
`examples/notes` is a list and an editor on native navigation: the
platform's header, the editor pushed for a result, a new note as a modal, a
"discard your changes?" back handler, a second tab, a `notes://` deep link
and a saved stack, with the notes shared through context.

## Async

Slow work (network, disk, heavy computation) runs in tasks on a background
pool, so the UI never waits for it. Results come back to the UI thread,
where they can change signals:

```rust
#[component]
fn Profile(id: u32) -> Widget {
    // Runs on mount, and again whenever `id` changes.
    let user = use_resource(id, |id| async move { fetch_user(id).await });
    match user.state() {
        ResourceState::Loading => ui! { Text("Loading…") },
        ResourceState::Ready(user) => ui! { Text(user.name) },
        ResourceState::Failed(e) => ui! {
            Button(label: "Retry ({e})", on_pressed: move |_| user.refetch())
        },
    }
}
```

- `use_resource(deps, fetch)` calls `fetch(deps)` after the component
  mounts and whenever `deps` differs from the previous render's.
  `state()` is `Loading`, `Ready(data)` or `Failed(error)`; `data()` keeps
  the last data while a new fetch runs; `loading()`, `error()`,
  `refetch()`.
- `use_future(|| async { .. })` runs a future on mount: `value()`,
  `pending()`, `restart()`, `cancel()`.
- `spawn(future)` and `spawn_then(future, |output| ..)` start a task from
  anywhere, an event handler say; `then` runs on the UI thread and returns
  a `TaskHandle` (`cancel()`, `is_pending()`).
- A task started by a component (while it renders, or from its handlers
  or effects) is cancelled when the component unmounts, and a resource's
  stale fetch when a new one starts: their results are dropped, never
  applied to a screen that has gone.
- Futures must be `Send` (they run on other threads); the closures that
  receive results need not be. `nilk::task::sleep` waits in a task.
- In debug builds, a flush that takes more than 16 ms (one frame at 60 Hz)
  logs a warning: move that work into a task.
- In tests, `TestApp::settle()` waits for the running tasks and applies
  their results.

## Lifecycle

```rust
#[component]
fn Compose() -> Widget {
    // Survives Android stopping the app in the background.
    let draft = use_saved_signal("compose.draft", String::new);
    let state = use_app_state();
    use_memory_warning(|| clear_thumbnail_cache());
    ui! { TextField(value: draft(), on_changed: move |t: String| draft.set(t)) }
}
```

- `use_app_state()` is `AppState::Active`, `Inactive` (a system dialog or
  the app switcher is over the app) or `Background`. Components and
  effects that read it run again when it changes.
- `use_memory_warning(|| ..)` runs when the system is low on memory
  (Android's `onTrimMemory`, iOS's `didReceiveMemoryWarning`): drop
  caches.
- Android may destroy the activity (some configuration changes, "Don't
  keep activities") or stop the whole process while the app is in the
  background, then recreate it when the user comes back. A
  `use_saved_signal("key", init)` keeps its value through that: it is
  saved with serde (as CBOR) in the activity's saved state, and restored
  when the component mounts again. Everything else starts afresh. The
  value's type needs `Serialize` and `Deserialize` (add `serde` with
  `derive` to your crate). Keep it small, such as text being typed or a
  selected tab: Android limits saved state to a few hundred KB.
- Restoring the navigation stack comes with native navigation.
- Tests: `TestApp::set_app_state`, `memory_warning`, `save_state` and
  `TestApp::restored(App::new(), &saved)`.

## Plugins

A plugin is a crate with a Rust API and the native code behind it, in
Kotlin and Swift. Add one to an app's `[dependencies]` and `cargo nilk`
builds its native code into the app, with nothing to set up by hand.

```sh
cargo nilk plugin new nilk-battery   # a working plugin, with mock tests
```

First-party plugins (in `plugins/`; `examples/plugins` uses them all):

| Crate | What it does |
|---|---|
| `nilk-storage` | Key-value storage of any serde value: SharedPreferences, UserDefaults |
| `nilk-http` | HTTP requests with JSON, on the task pool (pure Rust: rustls, Mozilla roots) |
| `nilk-query` | Cached, shared, retried and invalidated queries, infinite lists and mutations, like TanStack Query; pauses offline |
| `nilk-network` | Whether the device is online, and on Wi-Fi or a metered connection |
| `nilk-crypto` | Random bytes, UUIDs, SHA-2, HMAC, PBKDF2 and AES-256-GCM (pure Rust, RustCrypto) |
| `nilk-device-info` | Model, maker, OS version, emulator or not |
| `nilk-clipboard` | Copy and paste text |
| `nilk-haptics` | Impacts, selection ticks, success / warning / error |
| `nilk-url-launcher` | Open links in the browser or the app that handles them |
| `nilk-share` | The system share sheet, for text and links |
| `nilk-permissions` | Check and request the camera, microphone, photos, location, notifications |
| `nilk-secure-storage` | Secrets: encrypted with an Android Keystore key, or in the iOS Keychain |
| `nilk-local-auth` | Fingerprint, Face ID or the device PIN: strong biometrics on Android, LocalAuthentication on iOS |
| `nilk-date-picker` | The native date and time pickers: DatePickerDialog and TimePickerDialog, UIDatePicker |
| `nilk-calendar` | Add events to the user's calendar, in the system's own editor |
| `nilk-image-picker` | Pick photos or take one with the camera, as upright, scaled JPEGs |
| `nilk-notifications` | Local notifications, now or scheduled, and their taps |

The Rust side calls native methods through a `Channel` and gets typed
results; arguments and results are any serde types:

```rust
use nilk::plugin::{Call, Channel};

const CHANNEL: Channel = Channel::new("nilk_battery");

/// A future of `Result<f64, PluginError>`.
pub fn level() -> Call<f64> {
    CHANNEL.call("level", &())
}

/// Calls `f` with each new level until the task is cancelled (or the
/// component that started it unmounts).
pub fn on_change(f: impl FnMut(f64) + 'static) -> nilk::TaskHandle {
    CHANNEL.listen("change", f)
}
```

```kotlin
class NilkBatteryPlugin : NilkPlugin {
    override val channel = "nilk_battery"
    override fun onCall(call: NilkCall) {
        when (call.method) {
            "level" -> call.success(readLevel())
            else -> call.error("unimplemented", call.method)
        }
    }
}
```

- `call` returns a `Call<R>`: a future that owns what it needs (the
  arguments may be borrowed), to use in `use_resource`, `spawn_then` or
  any task. Errors are a `PluginError { code, message }`: from native code
  (`call.error(code, message)`), or `unimplemented`, `decode` (the result
  wasn't the expected type) and `no_platform` (no native side, in tests).
- Events: native code sends them with `host.emit(channel, event, value)`;
  Rust receives them with `listen` (on the UI thread) or `events` (an
  async stream). The plugin's `onListen` and `onCancel` say when Rust
  starts and stops listening.
- Values cross as CBOR. In Kotlin they are `Map`, `List`, `String`,
  `Long`, `Double`, `Boolean`, `ByteArray` and `null`; in Swift
  `[String: Any?]`, `[Any?]`, `String`, `Int64`, `Double`, `Bool`, `Data`
  and `nil`. A Rust struct is a map of its fields, a tuple a list.
- Native code runs on the main thread, and has the current activity
  (`host.activity`) or the view controller to present from
  (`host.viewController`). Android plugins also get activity results,
  permission results and the activity's intents (`onNewIntent`: the launch
  intent, then notification taps and links).
- The crate's `Cargo.toml` tells `cargo nilk` what to build in:

  ```toml
  [package.metadata.nilk.plugin.android]
  class = "com.example.nilk_battery.NilkBatteryPlugin"  # sources in android/
  dependencies = ["androidx.core:core-ktx:1.13.1"]      # Gradle
  permissions = ["android.permission.BATTERY_STATS"]
  application = ['<receiver android:name="com.example.nilk_battery.Low" />']  # in <application>

  [package.metadata.nilk.plugin.ios]
  class = "NilkBatteryPlugin"                           # sources in ios/
  frameworks = ["CoreHaptics"]
  info = { NSCameraUsageDescription = "Takes photos" }  # Info.plist
  ```

  Each Info.plist entry, the plugins' and the app's (`[ios] info` in
  `Nilk.toml`), defines a Swift flag `NILK_INFO_<key>`: code that App Store
  review only allows with a purpose string can be built only when there is
  one (`#if NILK_INFO_NSCameraUsageDescription`).

- Tests run against a mock of the native side:

  ```rust
  let native = nilk_test::MockPlatform::install();
  native.on("nilk_battery", "level", |()| Ok(0.8));
  native.emit("nilk_battery", "change", &0.7);
  ```

  `native.calls()`, `args()` and `listening()` show what the app did.

## Hot reload

`cargo nilk run android` (debug) keeps running after the launch and
watches the app's `.rs` files. Saving an edit inside a `ui!`, `rsx!` or
`StyleSheet!` block updates the running app in place (about a third of a second on a
Redmi Note 13, watching included), and every component keeps its state:
signals, hooks, what's in the lists. Any other edit rebuilds, reinstalls
and relaunches the app by itself (about 12 s for `examples/todo`), so you
can just keep saving. A file that doesn't parse (mid-edit) is skipped
until the next save.

Reloads in place:

- text, number and `true`/`false` literals anywhere in a block, including
  the text around `{holes}` in strings (`"{left} left"` → `"{left} to
  go"`);
- adding, removing, reordering and re-nesting widgets, and adding
  built-in widgets made of literals (`Text("Hi")`, `Row(spacing: 8,
  children: [..])`, `SizedBox(height: 12)`, ...);
- values: colors, enum values, `EdgeInsets`, `TextStyle` and the other
  style types, including their builder chains (`Colors::RED` →
  `Color::hex("#4F46E5")`, `CrossAxisAlignment::Start` → `..::Center`,
  `EdgeInsets::all(8)` → `EdgeInsets::symmetric(8, 16)`,
  `TextStyle::new().font_size(18)` → `...font_size(20).color(..)`);
- literal and value arguments added to built-in widgets (`max_lines: 2`,
  `main_axis_alignment: MainAxisAlignment::End`);
- `StyleSheet!` property values, and properties added to an entry;
- moving existing Rust code around: a handler, `{expr}`, `if` or `for`
  moves with its widget;
- the bodies of closures in widget syntax (`item_builder: |i| Text(..)`,
  `render_item={|t, _| <Text>..</Text>}`) and nested blocks.

Rebuilds: new or changed Rust code (expressions, handlers, a new `{hole}`
in a string, removing a non-literal argument, your own constants like
`INK` or `Palette::INK`), adding, removing or renaming `StyleSheet!`
entries and removing their properties, anything outside the blocks, and
new or deleted files.

How it works: with nilk's `hot-reload` feature (`cargo nilk run` turns it
on in debug builds; release builds and plain `cargo build` never have
it), each block is compiled twice: as usual, and as an interpreter of
patches that evaluates the block's Rust code in place and assembles the
widget tree a patch describes. The CLI diffs each saved file against the
source the app was built from, with the same parser the macros use, and
sends the patches over `adb reverse` (port 47474); the app applies them on
its next frame and re-renders every component. Without a patch a block
runs its usual code.

Widgets without keys are matched by their common prefix and suffix within
their parent, so inserting or removing one leaves its siblings alone (on
any re-render, not only hot reloads).

Limits: replacing a widget by one of another kind recreates it; its
signals are kept, but native state such as a scroll position or a text
field's cursor is not. `nilk` and `cargo-nilk` must be the same version
(the app says so, and the CLI rebuilds). Android only for now (the iOS
simulator is next); only files in the app's own directory are watched;
the app must depend on `nilk` directly.

Tests: the whole suite also runs with every block going through its patch
path (`NILK_HOT_IDENTITY=1 cargo test --workspace --features
nilk/hot-reload`), which must emit exactly the same native operations,
and `crates/nilk/tests/hot.rs` edits its own source and checks that state
survives and only what changed is touched.

## Phase 1 — Bootstrap

Phase 1 shows that Rust can own the app on both platforms. A thin native
shell loads the Rust library. Rust creates a native label and button. When
you tap the button, the native side calls into Rust, which updates the
label: "Tapped 1 times", "Tapped 2 times", and so on. The demo is
now `examples/hello`, and it runs unchanged on both platforms.

> Phase 2 replaced the Phase 1 `Backend` trait, `Runtime` and `Ctx` with the
> core runtime described in [Phase 2 — Core runtime](#phase-2--core-runtime).
> The platform bootstrap described here (entry points, threading, panics,
> logging, toolchains, build commands) still applies. Building and running
> is now done by `cargo nilk` (see [Getting started](#getting-started)).

### How it fits together

| | Android | iOS |
|---|---|---|
| Shell → Rust | `NilkActivity.onCreate` → `nativeStart(activity)` | `SceneDelegate.scene(_:willConnectTo:)` → `nilk_start(scene)` |
| Teardown | `onDestroy` → `nativeStop()` | `sceneDidDisconnect` → `nilk_stop()` |
| Tap → Rust | `NilkTapListener.onClick` → `nativeOnTap(viewId)` | Rust-defined Obj-C class `NilkPressTarget` (`onTap:`) |
| Root container | vertical `LinearLayout` (`setContentView`) | the root view controller's view, with frames stacked vertically |
| Object handles | JNI `GlobalRef` per view | `Retained<_>` per view, window and tap target |
| Logging | `android_logger` → Logcat, tag `nilk` | `oslog` → unified log, subsystem `dev.nilk` |

The entry points are generated by `nilk_android::export_app!` and
`nilk_ios::export_app!` in each example's `src/lib.rs`.

**Main thread.** All UI work runs on the main thread. Phase 1 starts no
background threads.

- **Android:**
  - The framework calls every entry point on the UI thread.
  - All state lives in a `thread_local!`.
  - The backend borrows the per-call `JNIEnv`, which is `!Send`.
  - Debug builds assert `Looper.myLooper() == Looper.getMainLooper()`.
- **iOS:**
  - Every entry point gets a `MainThreadMarker`. Calling one from another
    thread panics, and the panic is caught and logged.
  - `objc2-ui-kit` needs that marker to create any view, so off-main-thread
    UIKit calls don't compile.
  - All state lives in a `thread_local!`.

**Panics.** Every entry point, including the Obj-C `onTap:` method, runs
inside `nilk_core::ffi_guard`. `ffi_guard` uses `catch_unwind` to log the
panic and return, so a panic never unwinds into Kotlin or Swift.

- The workspace profiles must keep `panic = "unwind"`.
- A panic hook sends the panic message to Logcat or the unified log. Set
  `RUST_BACKTRACE=1` to include backtraces.
- On Android, a failed JNI call first logs and clears the pending Java
  exception, then panics.

**Handles.**
- **Android:** every view is held in a `GlobalRef`. `nativeStop` drops the
  table, which deletes every global ref.
- **iOS:** `UIControl` does not retain its targets, so Rust owns each
  `NilkPressTarget`. Before releasing them, Rust detaches them from their
  buttons.
- Every `unsafe` block has a `// SAFETY:` comment.

### Setup

Rust is pinned to **1.100** by `rust-toolchain.toml`, which also lists the
four mobile targets. `cargo nilk doctor` checks everything below.

**Android** (Linux, macOS or Windows):
- JDK 17 or newer.
- Android SDK with platform `android-36`, found through `ANDROID_HOME` or
  the default location (`~/Android/Sdk`, `~/Library/Android/sdk`).
- An NDK, for example `sdkmanager "ndk;27.1.12297006"`. The newest one
  installed is used (or `ANDROID_NDK_HOME`). `cargo nilk` links with it
  directly; `cargo-ndk` is not needed.
- Gradle doesn't need installing: the generated project has the wrapper.
  It uses Gradle 8.14.3, AGP 8.11.1 and Kotlin 2.2.0.

**iOS** (macOS only):
- Xcode 16 or later, with its command-line tools
  (`xcode-select --install`).
- `brew install xcodegen`.
- A Mac with Apple silicon. Only `aarch64-apple-ios-sim` is built, so
  Intel-Mac simulators are not supported.
- For a real device, an Apple developer team ID in `Nilk.toml`.

### Android: run on a device or emulator

```sh
cargo nilk run android --app examples/counter
cargo nilk run android --app examples/feed --release
```

**Emulator:** start one first (`$ANDROID_HOME/emulator/emulator -avd <name>`),
or use Android Studio's Device Manager.

**Physical device:**

1. Turn on Developer options, then USB debugging.
2. Connect the phone and accept the "Allow USB debugging?" prompt.
3. Check that `adb devices` lists the phone as `device`, not
   `unauthorized`.

> **Xiaomi / Redmi / POCO (MIUI, HyperOS):**
> - Also turn on **Developer options → Install via USB**. Without it, the
>   install fails with `INSTALL_FAILED_USER_RESTRICTED`.
> - Keep the phone unlocked, and tap **Install** on the dialog that appears
>   during the install.
> - `adb shell input …` additionally needs **USB debugging (Security
>   settings)**.

### iOS: build and run

> Not run yet: this repo has only been developed on Linux. `cargo nilk`'s
> iOS commands do what the old `scripts/build-ios.sh` did, plus the
> simulator steps below.

```sh
cargo nilk run ios --app examples/counter      # on the booted simulator (open -a Simulator)
cargo nilk build ios --app examples/counter    # → target/nilk/nilk-counter/ios/NilkCounter.xcodeproj
```

`build ios` builds `libnilk_<app>.a` for `aarch64-apple-ios` and
`aarch64-apple-ios-sim`, wraps both with `nilk.h` and the `NilkFFI` module
map into an XCFramework, and runs `xcodegen generate`. To run on an iPhone,
set `ios.team_id` in `Nilk.toml`, open the generated project and press ⌘R.
Rust logs appear in Xcode's console, or in Console.app filtered on
subsystem `dev.nilk`.

### Checks

```sh
cargo test --workspace                                       # everything, on the host
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --target aarch64-linux-android -p nilk-counter -p nilk-hello -- -D warnings
cargo clippy --target aarch64-apple-ios -p nilk-counter -p nilk-hello --no-default-features -- -D warnings
```

`--no-default-features` turns off the `oslog` feature. Its build script
compiles C against the iOS SDK, so that is the only way to type-check the
iOS backend on a machine without Xcode. Without the feature, logs go to
stderr, which the Xcode console shows and Console.app does not.

### Known limitations

- **Layout.** Layout is hard-coded. Android uses a centred vertical
  `LinearLayout`. iOS stacks frames from y = 160 pt, sizes them on autoresize
  width, and ignores safe areas. A real layout engine (Taffy) comes in a
  later phase.
- **State on recreation.** State is lost when the Android Activity is
  recreated, for example on rotation. `nativeStop` releases everything and
  `nativeStart` rebuilds from scratch, so the counter resets. The same
  applies when an iOS scene reconnects.
- **One scene / Activity at a time.** The state is a single
  `thread_local!`, and the iOS app sets
  `UIApplicationSupportsMultipleScenes = false`.
- **Handlers.** Only buttons can have tap handlers, and only the root can
  have children. A tap handler can update views, but it can't register new
  handlers.
- **Panics and state.** A panic caught by `ffi_guard` can leave the app's
  Rust state half-updated. Phase 1 logs it and keeps going. A panic raised
  while already unwinding still aborts.
- **iOS lifecycle.** The app uses the `UIScene` lifecycle only, because
  Apple will require it after iOS 26. iOS 15 is the minimum.
- **Release builds.** R8/ProGuard is disabled on Android. If you enable it,
  `proguard-rules.pro` keeps the `dev.nilk.*` classes that Rust looks up by
  name. Android release builds are debug-signed.
- **Main thread.** No API exists yet for posting work to the main thread from
  other threads. That arrives with the reactive core.
- **jni version.** The project uses `jni` 0.21. Version 0.22 is out and has
  a reworked API, and migrating to it is a follow-up.

## Phase 2 — Core runtime

Apps describe their UI as a tree of widgets, built from components and
reactive state. Nilk keeps a virtual tree. When state changes it re-renders
only the components that read that state, diffs their new output against
the old, and sends the smallest set of changes to the native widgets
through `Backend`. The app code is the same on Android and iOS.

### One widget API, two syntaxes

Every widget is a builder: `new(required args)`, then snake_case setters,
then `Into<Widget>`. `ui!` is a shorter way to write the same builder
calls. It has no features of its own, so anything written in `ui!` can be
written with builders.

```rust
use nilk::prelude::*;

#[component]
fn Counter(start: i32) -> Widget {
    let mut count = use_signal(|| start);
    ui! {
        Column(children: [
            Text("Count: {count}"),
            Button(label: "+1", on_pressed: move |_| count += 1),
            if count() > 5 { Text("That's a lot of presses") },
        ])
    }
}

// The same component with builders:
#[component]
fn CounterBuilders(start: i32) -> Widget {
    let mut count = use_signal(|| start);
    Column::new()
        .children(widgets![
            text!("Count: {count}"),
            Button::new().label("+1").on_pressed(move |_| count += 1),
            (count() > 5).then(|| Text::new("That's a lot of presses")),
        ])
        .into()
}
```

`crates/nilk/tests/widgets.rs` checks that these two emit identical native
operations, and `examples/counter` contains the whole demo app written
both ways, with a test that compares them op for op.

**Built-in widgets**

| Widget | Builder | `ui!` |
|---|---|---|
| `Column` (vertical stack) | `Column::new().children(..)` | `Column(children: [..])` |
| `Text` | `Text::new("hi")`, `text!("n = {n}")` | `Text("n = {n}")` |
| `Button` | `Button::new().label("Go").enabled(b).on_pressed(\|_\| ..)` | `Button(label: "Go", enabled: b, on_pressed: \|_\| ..)` |
| `Fragment` | `Fragment::new().children(..)` | `Fragment(children: [..])` |
| any component | `Counter::new().start(3)` | `Counter(start: 3)` |

- Every widget has `.key(k)` (`key: k` in `ui!`), where `k` is any `Display`
  value.
- `children(..)` takes anything iterable whose items are `Into<Widget>`: a
  `Vec`, an array, an iterator, or an `Option`. Use `widgets![a, b, c]`
  when the children have different types.

**`ui!` syntax**
- The form is `WidgetName(positional.., named: value, ..)`, which becomes
  `WidgetName::new(positional..).named(value)..`. Positional arguments must
  come first.
- `children: [..]` items can be:
  - a widget;
  - `if cond { .. } else if .. { .. } else { .. }`, where a missing `else`
    renders nothing;
  - `for pat in iter { .. }`;
  - `{expr}` for any `Into<Widget>` value.
- **When is a value a widget?** An argument is treated as a widget when it
  is a call to an `UpperCamelCase` path (other than `Some`, `Ok` or `Err`)
  with nothing after it. Anything else is an ordinary Rust expression.
  Wrap a value in `{..}` to force it to be an expression.
- String literals interpolate like `format!`. They also accept field
  access and method calls: `"{press.label}"`, `"{items.len():>3}"`.
  `text!("..")` does the same for builders.
- **Errors point at your code.** The generated code is spanned at the
  widget name and at each argument name, so mistakes are ordinary rustc
  errors in the right place, with rustc's suggestions:
  - an unknown widget: "a struct with a similar name exists: `Text`";
  - an unknown argument: "there is a method `label` with a similar name";
  - a wrong argument type;
  - a missing required prop: "missing required prop `start` for component
    `Counter`".

  Their exact output is locked in by trybuild tests in
  `crates/nilk/tests/ui`.
- The parser lives in `nilk-syntax`, a normal library that builds a
  syntax tree, so hot reload (in `cargo nilk`) parses and diffs exactly
  the syntax the macros compile. `nilk-macros` only generates code.

**Components** (`#[component]`)
- `#[component] fn Name(props..) -> Widget` generates a builder named
  `Name`, which you use like a built-in widget.
- Required props are type parameters of the builder (`Unset`/`Set`), so a
  missing one is a compile error naming it, in both syntaxes.
- Optional props:
  - `Option<T>` and `Widget` props;
  - a `children: Vec<Widget>` (or `Widget`) prop, set with
    `.children(..)`;
  - any prop marked `#[props(default)]` or `#[props(default = expr)]`.
- An `EventHandler<T>` prop takes a closure, the way `on_pressed` does.
- `key` and `new` are reserved names and can't be props.

### Signals and hooks

| Hook | Purpose |
|---|---|
| `use_signal(\|\| init)` → `Signal<T>` | state: `count()`, `get()`, `peek()`, `set()`, `update(\|v\| ..)`, `with(\|v\| ..)`, `+=`, `-=`, `Display` |
| `use_memo(\|\| ..)` → `Memo<T>` | derived value (`total()`); its readers update only when the value changes |
| `use_effect(\|\| ..)` | runs after mount, and after any commit where its inputs changed |
| `on_cleanup(\|\| ..)` | inside an effect: runs before the effect's next run and on unmount |
| `use_hook(\|\| ..)` | the primitive: a value kept across renders |

**Call syntax without `unsafe`.** `count()` works because `Signal<T>` and
`Memo<T>` implement `Deref<Target = dyn Fn() -> T>`.
- The `Fn` is a small closure leaked as `&'static`. Closures are pooled
  per value type and reused when a signal is freed, so the leak is bounded
  by the largest number of call-syntax signals alive at once.
- The closure reads through the signal's generational key, so calling a
  stale handle panics with a clear message instead of reading freed state.
- `nilk-core` stays `#![forbid(unsafe_code)]`.

**Hook rules**
1. Call hooks only at the top level of a component, never inside `if`,
   loops, closures or event handlers.
2. Call them in the same order on every render. Each hook slot records the
   source location it was created at. A different order, or a different
   number of hooks, panics with both locations.
3. Don't call hooks inside a hook's initialiser closure.
4. The closures passed to `use_memo` and `use_effect` are captured on the
   **first** render. Read changing inputs through signals, not through
   captured props.

### Architecture

```
 native event ──► VirtualDom::handle_event ──► handler writes signals
                                                   │ marks readers dirty
                                                   ▼
               Backend::request_flush (once) ──► platform main loop
                                                   │
 VirtualDom::flush: memos → dirty components (parents first) → diff → ops
                    → effects → repeat while effects changed state
```

**Reactive system** (`nilk-core/src/reactive.rs`)
- All values live in thread-local generational arenas, so `Signal<T>` and
  `Memo<T>` are `Copy` handles: an index plus a generation. They are
  `!Send`. The runtime is single-threaded.
- **Observers** are the things that react to signals: component renders,
  memos and effects. Reading a signal while an observer runs subscribes that
  observer. Its dependencies are rebuilt on every run, so `if` branches are
  tracked correctly.
- **Writes are batched.** A write marks the components that read the
  signal dirty, marks memos stale, and queues effects. Nothing re-renders
  until the next flush, and all the writes made during one event produce a
  single `request_flush`.
- **Memos are lazy.** They recompute when read, or at the start of a flush,
  and notify their readers only if the new value is `!=` the old one.
- **Ownership:** signals, memos and effects created while a component renders
  belong to that component. They are freed, after their effect cleanups
  run, when it unmounts.
- No `RefCell` borrow is held while user code runs. The core never touches
  a platform API; everything native goes through `Backend`.

**Components** (`widget.rs`, `vdom.rs`, `hooks.rs`)
- Each mounted component has a **scope** holding its props, its hook slots,
  its render observer, its last rendered tree, and the native parent node.
- **A component re-renders when:** a signal or memo it read changed, or its
  parent re-rendered and its props are not equal (`PartialEq`). `Widget` and
  `EventHandler` props never compare equal, so a component that takes them
  re-renders with its parent.
- **Lifecycle:**
  - mount: first render, create native nodes, then effects run;
  - re-render: diff and patch;
  - unmount: `remove_child` on the top node, then `destroy_node` for every
    native node, children first, then effect cleanups run and the owned
    signals are freed.

**Virtual tree and diff**
- `Widget` is `Empty` (a false `if`), an element (`Column`, `Text`,
  `Button`), a `Fragment`, or a component.
- **Native node ids:** the core allocates every `NodeId` and never reuses
  one. It also keeps a mirror of each native node's children, so every
  insert is "before node X" turned into an index.
- **Same node** (same kind, and the same key and component function): props,
  text and listeners are diffed in place. Otherwise the new node is created
  and inserted where the old one was, and the old one is removed.
- **Event handlers** live in the core's routing table, keyed by
  `(NodeId, EventKind)`. A re-render swaps the closure there, and the native
  side only hears about a listener being added or removed.
- **Children without keys** are matched by position.
- **Children with keys** (all keyed and unique; otherwise positional, with a
  warning in the log):
  1. Patch the common prefix and the common suffix.
  2. Match the middle by key, patching matches and removing old nodes that
     are gone.
  3. Keep the **longest increasing subsequence** of old positions in place.
     Create or move everything else, right to left, before the next
     sibling.

  The result is the minimum number of moves: moving one item is one
  `insert_child`, and reversing *n* items is *n − 1*.
- **A component re-rendering on its own** finds where its output goes by
  looking for the next native sibling in its ancestors' trees.

**Backend trait** (`backend.rs`)
```rust
fn create_node(&mut self, id: NodeId, kind: NodeKind);
fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue);
fn set_text(&mut self, node: NodeId, text: &str);
fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize); // moves if already a child
fn remove_child(&mut self, parent: NodeId, child: NodeId);
fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool);
fn destroy_node(&mut self, node: NodeId);
fn mount_root(&mut self, node: NodeId);
fn request_flush(&mut self);
```
Native events come back as `VirtualDom::handle_event(backend, node,
Event::Press(PressEvent))`.

**Scheduling.** The flush runs from the platform's main loop:
- **Android:** `request_flush` calls `NilkActivity.requestFlush()`, which
  `post`s `nativeFlush` to the main `Handler`.
- **iOS:** `request_flush` calls `DispatchQueue::main().exec_async(flush)`
  through `dispatch2`.

### Tests

`cargo test --workspace` runs everything on the host; no device is needed.
- **`crates/nilk-test/tests/ops.rs`** asserts the exact operations emitted
  for: first mount, a text change, a prop change and removal, a conditional
  insert or remove or replace, keyed list insert, remove, reorder (one
  move) and reverse (minimal moves), moving keyed components without
  re-rendering them, and unmount (order and effect cleanups).
  - It also covers: many writes in one event giving **one**
    `request_flush` and one render; a component that **doesn't read** a
    changed signal not re-rendering; a memo stopping propagation; and the
    hook-order panic.
  - `MockBackend` checks every op against a model of the native tree, so an
    invalid sequence fails the test.
- **`crates/nilk/tests/widgets.rs`** covers both syntaxes end to end:
  - the `ui!` and builder versions of the same Counter being identical;
  - components used in both syntaxes;
  - props with defaults, `children` and `child`;
  - a keyed `for`;
  - a child with equal props not re-rendering;
  - the trybuild compile-error tests.
- **`crates/nilk-core`** unit tests cover call syntax (tracking, reader
  reuse, stale handles), memos, effect cleanups and the operators.
- **`examples/counter/tests`** runs the demo app on the mock backend, in
  both syntaxes.

Debug builds log every backend op at debug level, so you can check on a
device that only the changed nodes update:

```sh
adb logcat -s nilk:*            # Android:  "op: set_text #3 \"Count: 1\"" ...
xcrun simctl spawn booted log stream --level debug --predicate 'subsystem == "dev.nilk"'   # iOS
```

### Status

- **Android:** `examples/counter` runs on a physical phone (arm64-v8a,
  Android 14). Pressing +1, −1, Reset and Clear presses logs the same
  minimal ops as the host tests: one `request_flush` per press, `set_text`
  only on changed texts, the conditional message inserted and removed, and
  keyed rows created and destroyed.
- **iOS:** the code type-checks (`clippy -D warnings` for device and
  simulator), but it has **not** been built or run yet. This machine has
  no Xcode.

### Known limitations

- **No layout or styling yet.** `Column` is a plain vertical stack: a
  `LinearLayout` on Android, a `UIStackView` on iOS. (Done in Phase 3.)
- **Widget detection in `ui!`** is syntactic (see above). A function call
  with an `UpperCamelCase` name that isn't a widget needs `{..}` around
  it.
- **Call syntax** needs `T: Clone` for signals and `T: Clone + PartialEq`
  for memos. Each pooled reader closure is a small allocation that is
  never freed (the bounded leak described above).
- **One `VirtualDom` per thread.** State resets when the Android Activity is
  recreated (for example on rotation) or the iOS scene reconnects.
- **Unowned signals.** Signals created outside a render (for example inside
  an event handler) have no owning component and live until the
  `VirtualDom` is dropped.
- **Panics during render.** A component that panics while rendering loses
  its hook state and starts again from scratch on its next render.
- **Runaway effects.** An effect that keeps writing the signals it reads
  stops after 100 flush rounds, with an error in the log.
- **Components** can't be generic yet. Every prop must be `Clone +
  PartialEq`.
- **Events.** `on_pressed` is the only event, and only on `Button`.
  (Phase 3 adds gestures, text input and scrolling.)

## Phase 3 — Layout and widgets

Layout is computed in Rust with [Taffy](https://github.com/DioxusLabs/taffy),
following Flutter's rules: constraints go down, sizes go up, and parents
place their children. Native views only receive the frames that result.
Text and native controls are measured by the platform; the core caches
those measurements. Layout-only widgets (`Padding`, `Row`, `Center`, ...)
create no native view.

```sh
cargo nilk run android --app examples/login     # or examples/feed, examples/hello
cargo nilk run android --app examples/feed --release
```

`Image.asset("logo.png")` reads the app's `assets/logo.png`. Gradle
packages that folder; on iOS it is copied into the app bundle.

### Widget reference

Each widget has a builder and a `ui!` form, and the two emit the same
operations. The tests check this for every widget, in
`crates/nilk/tests/{layout,layout_widgets,text,decoration,interactive,scroll}.rs`.
A required argument comes first (positional). Named constructors such as
`Image::network(url, ...)` work in `ui!` as well. A closure whose body is a
single widget call is written in `ui!` syntax too:
`item_builder: |i| Text("item {i}")`.

| Widget | `ui!` | Builder |
|---|---|---|
| Container | `Container(padding: EdgeInsets::all(8), color: Colors::WHITE, child: ..)` | `Container::new().padding(EdgeInsets::all(8)).color(Colors::WHITE).child(..)` |
| Padding | `Padding(padding: EdgeInsets::symmetric(16, 8), child: ..)` | `Padding::new().padding(EdgeInsets::symmetric(16, 8)).child(..)` |
| Center / Align | `Align(alignment: Alignment::TOP_RIGHT, child: ..)` | `Align::new().alignment(Alignment::TOP_RIGHT).child(..)` |
| SizedBox | `SizedBox(width: 40, height: 40)` | `SizedBox::new().width(40).height(40)` |
| Row / Column | `Column(spacing: 8, cross_axis_alignment: CrossAxisAlignment::Stretch, children: [..])` | `Column::new().spacing(8).cross_axis_alignment(CrossAxisAlignment::Stretch).children(widgets![..])` |
| Expanded / Flexible / Spacer | `Expanded(flex: 2, child: ..)`, `Spacer()` | `Expanded::new().flex(2).child(..)`, `Spacer::new()` |
| Stack / Positioned | `Stack(children: [.., Positioned(right: 8, top: 8, child: ..)])` | `Stack::new().children(widgets![.., Positioned::new().right(8).top(8).child(..)])` |
| Wrap | `Wrap(spacing: 8, run_spacing: 8, children: [..])` | `Wrap::new().spacing(8).run_spacing(8).children(..)` |
| AspectRatio / Opacity / ClipRRect | `ClipRRect(border_radius: BorderRadius::circular(8), child: ..)` | `ClipRRect::new().border_radius(BorderRadius::circular(8)).child(..)` |
| SafeArea | `SafeArea(child: ..)` | `SafeArea::new().child(..)` |
| DecoratedBox | `DecoratedBox(decoration: BoxDecoration::new().color(c), child: ..)` | `DecoratedBox::new().decoration(BoxDecoration::new().color(c)).child(..)` |
| Text | `Text("Hi {name}", style: TextStyle::new().font_size(20), max_lines: 2, overflow: TextOverflow::Ellipsis)` | `text!("Hi {name}").style(TextStyle::new().font_size(20)).max_lines(2).overflow(TextOverflow::Ellipsis)` |
| Rich text | `Text::rich(TextSpan::new().text("a").children([TextSpan::new().text("b").style(bold)]))` | same |
| Button | `Button(label: "Save", on_pressed: valid.then(\|\| handler))` | `Button::new().label("Save").on_pressed(valid.then(\|\| handler))` |
| GestureDetector | `GestureDetector(on_tap: move \|t\| .., on_pan_update: move \|d\| .., child: ..)` | `GestureDetector::new().on_tap(move \|t\| ..).on_pan_update(move \|d\| ..).child(..)` |
| TextField | `TextField(value: email(), on_changed: move \|s\| email.set(s), keyboard_type: TextInputType::EmailAddress)` | `TextField::new().value(email()).on_changed(move \|s\| email.set(s)).keyboard_type(TextInputType::EmailAddress)` |
| Image | `Image::network(url, height: 200, fit: BoxFit::Cover, placeholder: .., error_builder: \|e\| Text(e))` | `Image::network(url).height(200).fit(BoxFit::Cover).placeholder(..).error_builder(\|e\| Text::new(e))` |
| SingleChildScrollView | `SingleChildScrollView(controller: c.clone(), padding: EdgeInsets::all(24), child: ..)` | `SingleChildScrollView::new().controller(c.clone()).padding(EdgeInsets::all(24)).child(..)` |
| ListView | `ListView::separated(item_count: n, item_builder: \|i\| Row(..), separator_builder: \|_\| SizedBox(height: 1), on_end_reached: \|_\| ..)` | `ListView::separated().item_count(n).item_builder(\|i\| ..).separator_builder(\|_\| ..).on_end_reached(\|_\| ..)` |

Each `on_*` setter takes a closure, an `EventHandler`, or an `Option` of
one. `None` removes the handler; on `Button` it also disables the button,
as in Flutter. `use_scroll_controller()` returns a `ScrollController` with
`offset()`, `max_scroll_extent()` (both reactive), `jump_to` and
`animate_to`.

### Flutter → Nilk

| Flutter | Nilk |
|---|---|
| `Container(padding: EdgeInsets.all(8), child: ...)` | `Container(padding: EdgeInsets::all(8), child: ..)` |
| `EdgeInsets.symmetric(horizontal: 16, vertical: 8)` | `EdgeInsets::symmetric(16, 8)` (horizontal first) |
| `EdgeInsets.fromLTRB(l, t, r, b)` | `EdgeInsets::only(l, t, r, b)` |
| `Colors.blue`, `Color(0xFF2196F3)` | `Colors::BLUE`, `Color::new(0xFF2196F3)` |
| `const SizedBox(height: 8)` | `SizedBox(height: 8)` |
| `Column(children: [...])` | `Column(children: [..])`; `if`/`for` work inside `[..]` |
| `Text('Hi $name')` | `Text("Hi {name}")` |
| `TextStyle(fontWeight: FontWeight.bold)` | `TextStyle::new().font_weight(FontWeight::BOLD)` |
| `BoxDecoration(borderRadius: BorderRadius.circular(8))` | `BoxDecoration::new().border_radius(BorderRadius::circular(8))` |
| `ElevatedButton(onPressed: null, child: Text('Go'))` | `Button(label: "Go", on_pressed: None)` |
| `GestureDetector(onTap: () {...})` | `GestureDetector(on_tap: move \|_\| {..})` |
| `TextField(controller: c, onChanged: ...)` | `TextField(value: text(), on_changed: move \|s\| text.set(s))` (controlled by a signal) |
| `Image.asset('logo.png')`, `Image.network(url)` | `Image::asset("logo.png")`, `Image::network(url)` |
| `ListView.builder(itemCount: n, itemBuilder: (c, i) => ...)` | `ListView::builder(item_count: n, item_builder: \|i\| ..)` |
| `ScrollController()` + `dispose()` | `use_scroll_controller()` (lives as long as the component) |
| `setState(() => count++)` | `count += 1` on a `Signal` |
| `StatelessWidget` / `StatefulWidget` | `#[component] fn Name(props..) -> Widget` with hooks |
| `MediaQuery.of(context).size` / `.padding` | `use_window().size` / `use_safe_area()` |

### How the new widgets work

- **Text:** text is measured by the platform text engine (Android
  `StaticLayout`, UIKit `sizeThatFits:`). Widths follow Flutter's
  `TextWidthBasis.parent` by default.
- **Decoration:** a decoration is one style op. Android paints it with a
  `Drawable` (`NilkDecoration.kt`); iOS uses `CALayer` properties plus a
  gradient sublayer. A border insets the child, as it does in Flutter.
- **Events:** every native event goes through one entry point
  (`NilkEvents.nativeEvent` on Android, `NilkEventTarget` on iOS). An event
  raised while Rust is running is posted to the main loop, so calls into
  Rust never nest.
- **TextField is controlled, with no echo:** the field shows `value`, and
  what the user types arrives in `on_changed`. The core remembers the text
  the field last reported and never sends it back, so the cursor and the
  keyboard's composing state stay put. If the app changes the value (for
  example to upper-case it), the new value is sent. If the app rejects an
  edit (nothing re-renders), the field is put back to the app's value
  after the flush.
- **Image:** loaded off the UI thread through a memory cache and a disk
  cache.
  - Android decodes at most the view's size (or the screen's).
  - Until it loads, the image has no natural size; once loaded it is one
    logical pixel per image pixel (as in Flutter), scaled down to fit.
  - A placeholder or error builder is drawn over the image's box, in a
    `Stack` that passes its constraints through.
- **ListView:** it builds only the items within `cache_extent` (250 by
  default) of the viewport. Rows are reused by key from a free list: an
  item that scrolls in takes the row of one that scrolled out, and its
  native views are patched rather than recreated.
  - Item extents are measured once built. Until then they are estimated at
    the average measured extent (`estimated_item_extent` before any is
    measured), or fixed with `item_extent`.
  - Scrolling re-renders the list only when the viewport comes within half
    the cache extent of the edge of the built rows.
  - `on_end_reached` fires once per item count.

### Tests

The host tests (`cargo test --workspace`, more than 100 of them) cover each
widget's layout and ops, both syntaxes, and:

- TextField no-echo, edits the app changes, and edits it rejects;
- image placeholder, error, `src` changes and intrinsic sizing;
- scroll-view content sizes and `ScrollController`;
- list virtualization, row recycling (no native views created while
  scrolling), measured extents, `item_extent`, `separated` and
  `on_end_reached`.

`examples/feed/tests` scrolls through all 1,000 posts and checks that the
number of native views never grows. `examples/login/tests` drives the form.

### Status

- **Android** (Redmi, Android 14, MIUI, release build), checked on the
  phone:
  - **Login:** the asset logo, card and gradient, validation, Show/Hide,
    and the button enabling once the form is valid. No echo while typing.
  - **Feed:** flung through all 1,000 posts, loading 250 at a time. Network
    images, recycled rows, and 73–84 live views throughout. Memory rises
    while the bitmap cache fills (64 MB PSS at launch, 128–214 MB while
    flinging), then stops growing: it was lower at post #999 than at post
    #250. 0.95% janky frames. "Top" animates back to offset 0.
  - **Rotation:** in landscape (800×360, with the camera cutout inset on
    the left) both apps relayout to the new width. The feed keeps its
    scroll position, and the login keeps typed text when rotated back.
- **iOS:** type-checks for device and simulator (`clippy`). Not run: this
  machine has no Xcode.

### Known differences from Flutter

- **Text**
  - Android font sizes are in `sp`, so they follow the system font scale.
  - Line height (`height`) needs Android API 28.
  - On iOS, `TextAlign::End` maps to right, and `soft_wrap: false` is
    untested.
  - There is no `DefaultTextStyle` and no `TextOverflow::Fade`.
  - The default text colour is the platform's, not Flutter's black87.
  - On MIUI, weights draw lighter than in Flutter's bundled font, because
    the system font is used.
- **Decoration**
  - iOS draws only the first `BoxShadow`. Uneven border widths use the
    widest side.
  - On iOS, a `BoxShape::Circle` on a non-square box becomes a pill.
  - On Android before API 28, blurred shadows use a software layer.
- **Gestures**
  - A `GestureDetector` takes every touch in its bounds that its children
    don't (like `HitTestBehavior.opaque`). Once a pan starts it keeps the
    touch from ancestor scroll views.
  - There is no gesture arena beyond that: nested detectors don't compete.
- **TextField**
  - There is no `TextEditingController`, focus API or `InputDecoration`
    styling beyond `hint_text`.
  - `TextInputAction::Next` does not move focus on iOS.
  - `max_lines` is ignored on iOS (`UITextField` has one line).
- **Image**
  - On iOS the decode is not downsampled. The memory cache holds 64 images
    (Android's holds an eighth of the heap).
  - Asset images are always at scale 1: there are no `2.0x/` variants.
- **ListView**
  - Rows are recycled, so state kept inside an item belongs to its row.
    Keep it in the app, as the feed does with likes, or key it inside the
    item.
  - There is no `reverse` and no sticky headers.
  - Scroll physics, overscroll and scroll bars are the platform's (no
    bouncing on Android).
- **Keyboard**
  - The software keyboard is not part of the window metrics. Fields near
    the bottom can be covered; put forms in a `SingleChildScrollView`,
    which scrolls a focused field into view.

## rsx! — React Native style

A third way to write the same widgets, for people coming from React Native.
`rsx!` is JSX-like markup that expands to the same builder calls as `ui!`
(the parser turns it into the same syntax tree), so the three styles mix
freely and emit identical native operations.
`crates/nilk/tests/rsx.rs` checks this.

```rust
#[component]
fn Counter() -> Widget {
    let mut count = use_signal(|| 0);
    rsx! {
        <View style={styles.container}>
            <Text>"Count: {count}"</Text>
            <Button label="+1" on_press={move |_| count += 1} />
        </View>
    }
}

StyleSheet! {
    styles {
        container: { gap: 12, padding: 16 },
    }
}
```

```sh
cargo nilk run android --app examples/todo   # the rsx! todo app
```

### Syntax

- `<Name attr={expr} />` is `Name::new().attr(expr)`. Every widget and
  component works, not only the React Native-named ones. `<Name::ctor(args)>`
  calls a named constructor: `<Image::network(url) height={40} />`.
- Attribute values: `"text"` (interpolated like `Text("..")`), `{expr}`,
  `{<Element />}`, or a closure whose body is an element:
  `render_item={|item: &Todo, _| <Text>"{item.title}"</Text>}`.
  A bare attribute means `true`: `<TextInput secure_text_entry />`.
- Children go to `.child(..)` for single-child widgets (`Container`,
  `Padding`, `Expanded`, `GestureDetector`, `SafeArea`, ...) and to
  `.children(..)` otherwise. `if`, `for` and `{expr}` work as children.
- Text goes inside `<Text>`: `<Text>"Hi {name}"</Text>` or
  `<Text>{label}</Text>`. Text anywhere else is a compile error, as in React
  Native.
- Several root elements make a fragment. `key={..}` works on every element.
- Errors point at the source: a mismatched closing tag, a misspelled
  attribute (rustc suggests the right one) and a misspelled style property
  are reported on the exact token (see `crates/nilk/tests/ui/rsx_*.rs`).

### React Native widgets

| React Native | Nilk | Built from |
|---|---|---|
| `View` | `View` + `Style` | `Column` / `Row`, in `Container`, `Opacity`, `Padding`, `Expanded` as the style needs |
| `Text` | `Text` (`style` takes a `Style` or a `TextStyle`) | `Text` |
| `TextInput` | `TextInput` (`value`, `on_change_text`, `on_submit_editing`, `placeholder`, `secure_text_entry`, `keyboard_type`, `return_key_type`, `editable`, `number_of_lines`) | `TextField` |
| `FlatList` | `FlatList` (`data`, `render_item`, `item_separator`, `horizontal`, `on_end_reached`, `on_end_reached_threshold`, `estimated_item_size`) | `ListView::builder` / `ListView::separated` |
| `Button onPress` | `Button on_press` | `Button` (`on_press` is `on_pressed`) |
| `StyleSheet.create({..})` | `StyleSheet! { name { entry: { prop: value } } }` | a `static` of `Style`s, built once |

`Style` covers:

- **Flex:** `flex_direction`, `justify_content`, `align_items`,
  `align_self`, `gap`, `flex`, `flex_grow`, `flex_shrink`, `flex_basis`,
  `flex_wrap`.
- **Position:** `position` (`Position::Absolute`), `top`, `left`, `right`,
  `bottom`.
- **Spacing:** `padding*` and `margin*` (all sides, `_horizontal`,
  `_vertical`, and each side; the most specific wins).
- **Size:** `width`, `height`, `min_*`, `max_*`, `aspect_ratio`.
- **Box:** `background_color`, `opacity`, `overflow`.
- **Borders:** `border_width`, `border_color`, `border_radius`, and each
  per side or corner.
- **Shadows:** `shadow_color`, `shadow_offset`, `shadow_opacity`,
  `shadow_radius`, `elevation`.
- **Transform:** `transform` (a `ViewTransform`), `z_index`.
- **Text:** `color`, `font_size`, `font_weight`, `font_style`,
  `font_family`, `letter_spacing`, `line_height`, `text_align`,
  `text_decoration_line`, `text_decoration_color`,
  `text_decoration_style`, `text_transform`, `text_shadow_color`,
  `text_shadow_offset`, `text_shadow_radius`.

Property names are snake_case; values are Rust expressions
(`AlignItems::Center`, `Colors::WHITE`, `FontWeight::BOLD`).

### Differences from React Native

- A `View` lays out like Flutter's `Column`: `align_items` defaults to
  `Center`, not `Stretch`. Set `align_items: AlignItems::Stretch` for
  React Native's behaviour.
- A `FlatList` needs a bounded height: put it in `<Expanded>` or give it a
  sized parent (React Native's `flex: 1` on the list itself is not
  supported).
- `FlatList` re-renders rows from `data`, an `Rc<[T]>` (any `Vec<T>`
  converts); there is no `keyExtractor`: put `key={..}` on the row.
- Style arrays (`style={[a, b]}`), `Style::merge`, and conditional styles
  (`(a, cond.then_some(b))` or `[Some(a), cond.then_some(b)]`) merge left to
  right.
- Percentage sizes use `pct(50)` (or `Dimension::percent(50)`) instead of
  `"50%"` strings; `Pressable` isn't provided (use `GestureDetector`).

### Status

`examples/todo` was run on the Redmi (debug build): adding todos from the
keyboard's Done key, the `FlatList` with separators, tap to mark done,
Delete, and Clear done enabling only when something is done.
