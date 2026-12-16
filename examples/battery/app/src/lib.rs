//! Shows the battery level and whether the phone is charging, with the
//! nilk-battery plugin beside it. Plug the phone in or out to see it change.

use nilk::prelude::*;
use nilk_battery::use_battery;

#[component]
pub fn App() -> Widget {
    let (level, status) = match use_battery() {
        Some(b) => (
            format!("{:.0}%", b.level * 100.0),
            if b.charging { "Charging" } else { "On battery" },
        ),
        None => ("…".to_string(), ""),
    };
    ui! {
        SafeArea(child: Center(child: Column(spacing: 8, children: [
            Text(level, style: TextStyle::new().font_size(48)),
            Text(status),
        ])))
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
