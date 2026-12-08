//! The notes app on the mock backend: navigating, editing, and back.

use nilk::{EventKind, PropValue};
use nilk_notes::App;
use nilk_test::TestApp;

/// Taps the note titled `title` (its row's `GestureDetector`).
fn open_note(app: &mut TestApp, title: &str) {
    let mut node = app.text_node(title);
    while !app.backend.listens(node, EventKind::Tap) {
        node = app.backend.parent(node).expect("a tappable row");
    }
    app.tap(node, 1.0, 1.0);
}

fn enabled(app: &TestApp, label: &str) -> bool {
    app.backend.prop(app.button(label), "enabled") != Some(&PropValue::Bool(false))
}

#[test]
fn writes_a_new_note() {
    let mut app = TestApp::new(App::new());
    assert!(app.tree().contains("1 notes"), "{}", app.tree());
    app.press_button("New");
    assert!(app.tree().contains("New note"), "{}", app.tree());
    assert!(!enabled(&app, "Save"));
    let title = app.field(0);
    app.type_text(title, "Groceries");
    let body = app.field(1);
    app.type_text(body, "milk\neggs");
    app.press_button("Save");
    let tree = app.tree();
    assert!(tree.contains("2 notes"), "{tree}");
    assert!(tree.contains("Groceries"), "{tree}");
    assert!(tree.contains("Text \"milk\""), "{tree}");
}

#[test]
fn edits_a_note_and_back_asks_first() {
    let mut app = TestApp::new(App::new());
    open_note(&mut app, "Welcome");
    assert!(app.tree().contains("Edit note"), "{}", app.tree());
    let title = app.field(0);
    app.type_text(title, "Hello");

    // The system back button asks before dropping the edit...
    assert!(app.back());
    assert!(
        app.tree().contains("Discard your changes?"),
        "{}",
        app.tree()
    );
    app.press_button("Keep editing");
    // ...and so does the Back button.
    app.press_button("Back");
    assert!(
        app.tree().contains("Discard your changes?"),
        "{}",
        app.tree()
    );
    // Back again while asking: leave without saving.
    assert!(app.back());
    let tree = app.tree();
    assert!(tree.contains("Welcome"), "{tree}");
    assert!(!tree.contains("Hello"), "{tree}");
}

#[test]
fn unchanged_notes_go_straight_back() {
    let mut app = TestApp::new(App::new());
    open_note(&mut app, "Welcome");
    assert!(app.back());
    assert!(app.tree().contains("1 notes"), "{}", app.tree());
    // On the list, back leaves the app.
    assert!(!app.back());
}

#[test]
fn deletes_a_note() {
    let mut app = TestApp::new(App::new());
    open_note(&mut app, "Welcome");
    app.press_button("Delete");
    assert!(app.tree().contains("0 notes"), "{}", app.tree());
}
