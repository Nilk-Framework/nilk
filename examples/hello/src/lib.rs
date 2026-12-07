//! The Phase 1 demo, rewritten with `ui!`.

use nilk::prelude::*;

#[component]
pub fn App() -> Widget {
    let mut presses = use_signal(|| 0u32);
    ui! {
        Column(children: [
            if presses() == 0 {
                Text("Tap the button")
            } else {
                Text("Tapped {presses} times")
            },
            Button(label: "Tap me", on_pressed: move |_| presses += 1),
        ])
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
