//! The device's model, maker and operating system.
//!
//! ```ignore
//! let info = nilk_device_info::get().await?;
//! ```

use nilk::plugin::{Call, Channel};
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk.device_info");

/// What the device and its OS report about themselves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// `"android"` or `"ios"`.
    pub os: String,
    /// Like `"14"` or `"18.2"`.
    pub os_version: String,
    /// Android's API level (`Build.VERSION.SDK_INT`); `None` on iOS.
    pub sdk_int: Option<u32>,
    /// Like `"Pixel 8"`; on iOS the hardware identifier, like
    /// `"iPhone16,1"`.
    pub model: String,
    /// Like `"Google"`; `"Apple"` on iOS.
    pub manufacturer: String,
    /// `false` on an emulator or simulator.
    pub is_physical_device: bool,
}

/// Information about the device the app runs on.
pub fn get() -> Call<DeviceInfo> {
    CHANNEL.call("get", &())
}
