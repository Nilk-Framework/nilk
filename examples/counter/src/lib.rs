//! Phase 2 demo. Written only against `nilk`; the two lines at the bottom
//! export it through each platform's entry points.

use nilk::prelude::*;

/// One entry in the list of taps.
#[derive(Clone, PartialEq)]
struct TapRecord {
    id: u32,
    label: String,
}

/// Appends a record of what was tapped (newest first).
fn record(taps: Signal<Vec<TapRecord>>, next_id: Signal<u32>, what: &str) {
    let id = next_id.peek();
    next_id.set(id + 1);
    taps.update(|t| {
        t.insert(
            0,
            TapRecord {
                id,
                label: format!("#{id}: {what}"),
            },
        )
    });
}

#[component]
pub fn App() -> Element {
    let mut count = use_signal(|| 0i32);
    let taps = use_signal(Vec::<TapRecord>::new);
    let next_id = use_signal(|| 1u32);
    let tap_count = use_memo(move || taps.with(Vec::len));

    use_effect(move || nilk::log::info!("count is now {count}"));

    rsx! {
        View {
            Text { "Count: {count}" }
            if count.get() > 5 {
                Text { "That's a lot of taps!" }
            }
            Button {
                label: "+1",
                on_tap: move |_| {
                    count += 1;
                    record(taps, next_id, "+1");
                }
            }
            Button {
                label: "-1",
                on_tap: move |_| {
                    count -= 1;
                    record(taps, next_id, "-1");
                }
            }
            Button {
                label: "Reset",
                enabled: count.get() != 0,
                on_tap: move |_| {
                    count.set(0);
                    record(taps, next_id, "reset");
                }
            }
            Text { "Taps: {tap_count}" }
            Button {
                label: "Clear taps",
                enabled: tap_count.get() > 0,
                on_tap: move |_| taps.set(Vec::new())
            }
            for tap in taps.get() {
                Text { key: tap.id, "{tap.label}" }
            }
        }
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
