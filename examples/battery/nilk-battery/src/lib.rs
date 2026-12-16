//! nilk-battery: the battery level and whether the device is charging.
//!
//! An example of a plugin made with `cargo nilk plugin new`, the way one
//! outside this repository would be. The native side is in `android/`
//! (Kotlin) and `ios/` (Swift).

use nilk::TaskHandle;
use nilk::plugin::{Call, Channel, PluginError};
use nilk::prelude::*;
use serde::{Deserialize, Serialize};

const CHANNEL: Channel = Channel::new("nilk_battery");

/// The battery's state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    /// From 0.0 (empty) to 1.0 (full).
    pub level: f32,
    /// Charging, or full and still plugged in.
    pub charging: bool,
}

/// The battery level, from 0.0 to 1.0.
pub fn level() -> Call<f32> {
    CHANNEL.call("level", &())
}

/// Whether the device is charging, or full and still plugged in.
pub fn is_charging() -> Call<bool> {
    CHANNEL.call("is_charging", &())
}

/// Calls `f` when the level or the charging state changes, until the
/// returned task is cancelled (or, started while a component renders,
/// until it unmounts).
pub fn on_change(f: impl FnMut(Battery) + 'static) -> TaskHandle {
    CHANNEL.listen("change", f)
}

/// The battery's state, or `None` until the native side first answers.
/// The component re-renders when it changes.
pub fn use_battery() -> Option<Battery> {
    let battery = use_signal(|| None);
    use_hook(|| {
        // Only the first listener starts the native side, which then sends
        // the state, so each hook also asks for it.
        let now = async { Ok::<_, PluginError>((level().await?, is_charging().await?)) };
        (
            on_change(move |b| battery.set(Some(b))),
            spawn_then(now, move |now| {
                // A change may have arrived first, and is newer.
                if let (Ok((level, charging)), None) = (now, battery.peek()) {
                    battery.set(Some(Battery { level, charging }));
                }
            }),
        )
    });
    battery.get()
}
