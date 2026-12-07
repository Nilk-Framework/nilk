//! Phase 2 demo: +1 / -1 / Reset, a message above 5, and a keyed list of
//! presses you can add to and clear.
//!
//! The same app is written twice, once per syntax: [`ui_syntax::App`]
//! (exported to the platforms) and [`builders::App`]. A test checks that
//! both emit exactly the same native operations.

use nilk::prelude::*;

/// One entry in the list of presses.
#[derive(Clone, PartialEq)]
pub struct Press {
    id: u32,
    label: String,
}

/// Appends a record of what was pressed (newest first).
fn record(presses: Signal<Vec<Press>>, next_id: Signal<u32>, what: &str) {
    let id = next_id.peek();
    next_id.set(id + 1);
    presses.update(|p| {
        p.insert(
            0,
            Press {
                id,
                label: format!("#{id}: {what}"),
            },
        )
    });
}

pub mod ui_syntax {
    use super::*;

    #[component]
    pub fn App() -> Widget {
        let mut count = use_signal(|| 0i32);
        let presses = use_signal(Vec::<Press>::new);
        let next_id = use_signal(|| 1u32);
        let total = use_memo(move || presses.with(Vec::len));

        use_effect(move || nilk::log::info!("count is now {count}"));

        ui! {
            SafeArea(child: Column(children: [
                Text("Count: {count}"),
                if count() > 5 { Text("That's a lot of presses!") },
                Button(label: "+1", on_pressed: move |_| {
                    count += 1;
                    record(presses, next_id, "+1");
                }),
                Button(label: "-1", on_pressed: move |_| {
                    count -= 1;
                    record(presses, next_id, "-1");
                }),
                Button(label: "Reset", enabled: count() != 0, on_pressed: move |_| {
                    count.set(0);
                    record(presses, next_id, "reset");
                }),
                Text("Presses: {total}"),
                Button(label: "Clear presses", enabled: total() > 0,
                       on_pressed: move |_| presses.set(Vec::new())),
                for press in presses() {
                    Text("{press.label}", key: press.id)
                },
            ]))
        }
    }
}

pub mod builders {
    use super::*;

    #[component]
    pub fn App() -> Widget {
        let mut count = use_signal(|| 0i32);
        let presses = use_signal(Vec::<Press>::new);
        let next_id = use_signal(|| 1u32);
        let total = use_memo(move || presses.with(Vec::len));

        use_effect(move || nilk::log::info!("count is now {count}"));

        let rows: Vec<Text> = presses()
            .into_iter()
            .map(|press| Text::new(press.label).key(press.id))
            .collect();

        SafeArea::new()
            .child(Column::new().children(widgets![
                text!("Count: {count}"),
                (count() > 5).then(|| Text::new("That's a lot of presses!")),
                Button::new().label("+1").on_pressed(move |_| {
                    count += 1;
                    record(presses, next_id, "+1");
                }),
                Button::new().label("-1").on_pressed(move |_| {
                    count -= 1;
                    record(presses, next_id, "-1");
                }),
                Button::new()
                    .label("Reset")
                    .enabled(count() != 0)
                    .on_pressed(move |_| {
                        count.set(0);
                        record(presses, next_id, "reset");
                    }),
                text!("Presses: {total}"),
                Button::new()
                    .label("Clear presses")
                    .enabled(total() > 0)
                    .on_pressed(move |_| presses.set(Vec::new())),
                rows,
            ]))
            .into()
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(ui_syntax::App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(ui_syntax::App);
