//! App state, memory warnings and saved state, on the mock backend.

use std::cell::Cell;
use std::rc::Rc;

use nilk::prelude::*;
use nilk_test::TestApp;
use serde::{Deserialize, Serialize};

#[test]
fn app_state_rerenders_readers() {
    let mut app = TestApp::with(|| {
        let state = use_app_state();
        ui! { Text("state {state:?}") }
    });
    assert!(app.tree().contains("state Active"), "{}", app.tree());
    app.set_app_state(AppState::Background);
    assert!(app.tree().contains("state Background"), "{}", app.tree());
    app.set_app_state(AppState::Active);
    assert!(app.tree().contains("state Active"), "{}", app.tree());
}

#[test]
fn effects_that_read_app_state_run_on_change() {
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    let s = seen.clone();
    let mut app = TestApp::with(move || {
        let s = s.clone();
        use_effect(move || s.borrow_mut().push(use_app_state()));
        ui! { Text("x") }
    });
    app.set_app_state(AppState::Inactive);
    app.set_app_state(AppState::Inactive); // no change: no run
    app.set_app_state(AppState::Background);
    assert_eq!(
        *seen.borrow(),
        [AppState::Active, AppState::Inactive, AppState::Background]
    );
}

#[derive(Clone, PartialEq)]
struct Counter(Rc<Cell<u32>>);

#[component]
fn Cache(warnings: Counter) -> Widget {
    let w = warnings.0.clone();
    use_memory_warning(move || w.set(w.get() + 1));
    ui! { Text("cache") }
}

#[test]
fn memory_warnings_reach_mounted_components_only() {
    let warnings = Counter(Rc::new(Cell::new(0)));
    let shown = Signal::new(true);
    let w = warnings.clone();
    let mut app = TestApp::with(move || {
        let warnings = w.clone();
        if shown.get() {
            ui! { Cache(warnings: warnings) }
        } else {
            ui! { Text("none") }
        }
    });
    app.memory_warning();
    assert_eq!(warnings.0.get(), 1);
    app.update(|| shown.set(false));
    app.memory_warning();
    assert_eq!(warnings.0.get(), 1);
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
struct Draft {
    title: String,
    tags: Vec<String>,
}

#[component]
fn Editor() -> Widget {
    let mut taps = use_saved_signal("taps", || 0u32);
    let draft = use_saved_signal("draft", Draft::default);
    let unsaved = use_signal(|| 0u32);
    let title = draft.with(|d| d.title.clone());
    let tags = draft.with(|d| d.tags.join(","));
    ui! {
        Column(children: [
            Text("taps {taps} unsaved {unsaved} title {title} tags {tags}"),
            Button(label: "tap", on_pressed: move |_| {
                taps += 1;
                unsaved.update(|u| *u += 1);
                draft.update(|d| {
                    d.title = format!("t{}", d.tags.len());
                    d.tags.push("x".into());
                });
            }),
        ])
    }
}

#[test]
fn saved_signals_survive_a_restart() {
    let mut app = TestApp::new(Editor::new());
    app.press_button("tap");
    app.press_button("tap");
    let saved = app.save_state();
    drop(app);

    let app = TestApp::restored(Editor::new(), &saved);
    let tree = app.tree();
    assert!(
        tree.contains("taps 2 unsaved 0 title t1 tags x,x"),
        "{tree}"
    );
}

#[test]
fn unclaimed_values_are_kept_and_bad_ones_ignored() {
    let shown = Signal::new(false);
    let mut app = TestApp::with(move || {
        let n = use_saved_signal("n", || 5i32);
        let note = if shown.get() {
            ui! { Editor() }
        } else {
            ui! { Text("closed") }
        };
        ui! { Column(children: [Text("n {n}"), { note }]) }
    });
    app.update(|| shown.set(true));
    app.press_button("tap");
    let saved = app.save_state();
    drop(app);

    // The editor is closed after the restart: its values are kept for when
    // it opens. "n" is now a string: it doesn't decode, so the default is
    // used.
    let shown = Signal::new(false);
    let mut app = TestApp::with_restored(
        move || {
            let n = use_saved_signal("n", || "fresh".to_string());
            let note = if shown.get() {
                ui! { Editor() }
            } else {
                ui! { Text("closed") }
            };
            ui! { Column(children: [Text("n {n}"), { note }]) }
        },
        &saved,
    );
    assert!(app.tree().contains("n fresh"), "{}", app.tree());
    let resaved = app.save_state();
    app.update(|| shown.set(true));
    assert!(app.tree().contains("taps 1"), "{}", app.tree());
    drop(app);

    // Saving again before the editor opened kept its values.
    let app = TestApp::restored(Editor::new(), &resaved);
    assert!(app.tree().contains("taps 1"), "{}", app.tree());
}

#[test]
fn corrupt_saved_state_is_ignored() {
    let app = TestApp::restored(Editor::new(), b"not cbor at all");
    assert!(app.tree().contains("taps 0"), "{}", app.tree());
}
