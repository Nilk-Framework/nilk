//! nilk-alert against a mock native side.

use nilk::prelude::*;
use nilk_alert::{Alert, AlertResult, AlertStyle};
use nilk_test::{MockPlatform, TestApp};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug)]
struct NativeAlert {
    title: String,
    message: Option<String>,
    actions: Vec<NativeAction>,
    text_field_placeholder: Option<String>,
    style: String,
}

#[derive(Deserialize, Debug)]
struct NativeAction {
    label: String,
    #[allow(dead_code)]
    style: String,
}

fn run<T: Send + 'static>(future: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let o = out.clone();
    let future = std::cell::Cell::new(Some(future));
    let mut app = TestApp::with(move || {
        let o = o.clone();
        if let Some(f) = future.take() {
            use_hook(move || spawn_then(f, move |v| *o.borrow_mut() = Some(v)));
        }
        ui! { Text("x") }
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("task finished")
}

#[derive(Serialize)]
struct NativeResult {
    index: usize,
    text: Option<String>,
}

#[test]
fn show_sends_title_and_actions() {
    let native = MockPlatform::install();
    native.on("nilk.alert", "show", |_: NativeAlert| {
        Ok(Some(NativeResult {
            index: 1,
            text: None,
        }))
    });
    let result = run(Alert::new("Delete?")
        .action("Cancel", AlertStyle::Cancel)
        .action("Delete", AlertStyle::Destructive)
        .show());
    assert_eq!(result, Some(1));
    let sent = native.args::<NativeAlert>("nilk.alert", "show");
    assert_eq!(sent[0].title, "Delete?");
    assert_eq!(sent[0].actions.len(), 2);
    assert_eq!(sent[0].actions[1].label, "Delete");
    assert_eq!(sent[0].style, "alert");
}

#[test]
fn dismiss_returns_none() {
    let native = MockPlatform::install();
    native.on("nilk.alert", "show", |_: NativeAlert| {
        Ok(None::<NativeResult>)
    });
    let result = run(Alert::new("Sure?").show());
    assert_eq!(result, None);
    let _ = native.args::<NativeAlert>("nilk.alert", "show");
}

#[test]
fn sheet_sets_style() {
    let native = MockPlatform::install();
    native.on("nilk.alert", "show", |_: NativeAlert| {
        Ok(Some(NativeResult {
            index: 0,
            text: None,
        }))
    });
    let result = run(Alert::new("Choose")
        .action("Camera", AlertStyle::Default)
        .action("Cancel", AlertStyle::Cancel)
        .sheet());
    assert_eq!(result, Some(0));
    let sent = native.args::<NativeAlert>("nilk.alert", "show");
    assert_eq!(sent[0].style, "sheet");
}

#[test]
fn text_field_returned() {
    let native = MockPlatform::install();
    native.on("nilk.alert", "show", |_: NativeAlert| {
        Ok(Some(NativeResult {
            index: 1,
            text: Some("My new name".into()),
        }))
    });
    let result = run(Alert::new("Rename")
        .text_field("New name")
        .action("Cancel", AlertStyle::Cancel)
        .action("OK", AlertStyle::Default)
        .show_with_text());
    assert_eq!(
        result,
        Some(AlertResult {
            index: 1,
            text: Some("My new name".into()),
        })
    );
    let sent = native.args::<NativeAlert>("nilk.alert", "show");
    assert_eq!(sent[0].text_field_placeholder.as_deref(), Some("New name"));
}

#[test]
fn message_is_optional() {
    let native = MockPlatform::install();
    native.on("nilk.alert", "show", |_: NativeAlert| {
        Ok(Some(NativeResult {
            index: 0,
            text: None,
        }))
    });
    run(Alert::new("OK?")
        .message("This cannot be undone.")
        .action("OK", AlertStyle::Default)
        .show())
    .unwrap();
    let sent = native.args::<NativeAlert>("nilk.alert", "show");
    assert_eq!(sent[0].message.as_deref(), Some("This cannot be undone."));
}
