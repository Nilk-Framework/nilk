//! {{crate_name}}: a Nilk plugin.
//!
//! The Rust API is plain async functions over a [`Channel`]; the native
//! side, in `android/` (Kotlin) and `ios/` (Swift), answers it. Apps that
//! depend on this crate get the native code built in by `cargo nilk`.

use nilk::plugin::{Channel, PluginError};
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
pub async fn platform() -> Result<Platform, PluginError> {
    CHANNEL.call("platform", &()).await
}

/// A greeting for `name`, made by native code.
pub async fn greet(name: &str) -> Result<String, PluginError> {
    CHANNEL.call("greet", name).await
}

/// Calls `f` with a count every second, until the returned task is
/// cancelled (or, started while a component renders, until it unmounts).
pub fn on_tick(f: impl FnMut(u64) + 'static) -> TaskHandle {
    CHANNEL.listen("tick", f)
}
