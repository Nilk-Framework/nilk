//! {{crate_name}}: a Nilk plugin.
//!
//! The Rust API is functions returning a [`Call`]: a future that owns its
//! arguments, to run in a task (`use_resource`, `spawn_then`). The native
//! side, in `android/` (Kotlin) and `ios/` (Swift), answers it. Apps that
//! depend on this crate get the native code built in by `cargo nilk`.

use nilk::plugin::{Call, Channel};
use nilk::TaskHandle;
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("{{channel}}");

/// The operating system the app runs on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Platform {
    pub os: String,
    pub version: String,
}

/// The operating system's name and version.
pub fn platform() -> Call<Platform> {
    CHANNEL.call("platform", &())
}

/// A greeting for `name`, made by native code.
pub fn greet(name: &str) -> Call<String> {
    CHANNEL.call("greet", name)
}

/// Calls `f` with a count every second, until the returned task is
/// cancelled (or, started while a component renders, until it unmounts).
pub fn on_tick(f: impl FnMut(u64) + 'static) -> TaskHandle {
    CHANNEL.listen("tick", f)
}
