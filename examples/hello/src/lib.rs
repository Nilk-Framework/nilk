//! The Phase 1 demo, rewritten with `rsx!`.

use nilk::prelude::*;

#[component]
pub fn App() -> Element {
    let mut taps = use_signal(|| 0u32);
    rsx! {
        View {
            if taps.get() == 0 {
                Text { "Tap the button" }
            } else {
                Text { "Tapped {taps} times" }
            }
            Button { label: "Tap me", on_tap: move |_| taps += 1 }
        }
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
