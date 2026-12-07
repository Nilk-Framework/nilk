//! The rsx! todo app on the mock backend.

use nilk_test::TestApp;
use nilk_todo::App;

fn add(app: &mut TestApp, title: &str) {
    let field = app.field(0);
    app.type_text(field, title);
    app.submit(field);
}

/// Taps the title `text` (its `GestureDetector` is the text's parent).
fn tap_title(app: &mut TestApp, text: &str) {
    let detector = app.backend.parent(app.text_node(text)).unwrap();
    app.tap(detector, 1.0, 1.0);
}

#[test]
fn starts_with_one_todo() {
    let app = TestApp::new(App::new());
    let tree = app.tree();
    assert!(tree.contains("Text \"Todos\""), "{tree}");
    assert!(tree.contains("Text \"1 left\""), "{tree}");
    assert!(tree.contains("Text \"Try rsx!\""), "{tree}");
    assert!(!tree.contains("Nothing to do."), "{tree}");
}

#[test]
fn submitting_adds_a_todo_and_clears_the_field() {
    let mut app = TestApp::new(App::new());
    add(&mut app, "  Buy milk ");
    let tree = app.tree();
    assert!(tree.contains("Text \"Buy milk\""), "{tree}");
    assert!(tree.contains("Text \"2 left\""), "{tree}");
    assert_eq!(
        app.backend.prop(app.field(0), "value"),
        Some(&nilk::PropValue::Str(String::new()))
    );

    // Blank input adds nothing.
    add(&mut app, "   ");
    assert!(app.tree().contains("Text \"2 left\""));
}

#[test]
fn tapping_toggles_done_and_clear_done_removes_it() {
    let mut app = TestApp::new(App::new());
    add(&mut app, "Buy milk");

    tap_title(&mut app, "Try rsx!");
    let tree = app.tree();
    assert!(tree.contains("Text \"✓ Try rsx!\""), "{tree}");
    assert!(tree.contains("Text \"1 left\""), "{tree}");

    tap_title(&mut app, "✓ Try rsx!");
    assert!(app.tree().contains("Text \"Try rsx!\""));
    tap_title(&mut app, "Try rsx!");

    app.press_button("Clear done");
    let tree = app.tree();
    assert!(!tree.contains("Try rsx!"), "{tree}");
    assert!(tree.contains("Text \"Buy milk\""), "{tree}");
}

#[test]
fn delete_removes_the_row_and_the_last_one_shows_empty() {
    let mut app = TestApp::new(App::new());
    app.press_button("Delete");
    let tree = app.tree();
    assert!(tree.contains("Text \"Nothing to do.\""), "{tree}");
    assert!(tree.contains("Text \"0 left\""), "{tree}");
    assert!(!tree.contains("Button \"Delete\""), "{tree}");
}
