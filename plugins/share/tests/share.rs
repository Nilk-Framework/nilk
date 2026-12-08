//! nilk-share against a mock native side.

use nilk_test::MockPlatform;
use serde::Deserialize;

/// Runs `future` in a task of a test app and returns its output.
fn run<T: Send + 'static>(future: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let o = out.clone();
    let future = std::cell::Cell::new(Some(future));
    let mut app = nilk_test::TestApp::with(move || {
        let o = o.clone();
        if let Some(f) = future.take() {
            nilk::use_hook(move || nilk::spawn_then(f, move |v| *o.borrow_mut() = Some(v)));
        }
        nilk::Text::new("x").into()
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("the task finished")
}

#[derive(Deserialize, Debug, PartialEq)]
struct Text {
    text: String,
    subject: Option<String>,
}

#[test]
fn sends_the_text_and_subject() {
    let native = MockPlatform::install();
    native.on("nilk.share", "text", |_: Text| Ok(()));
    run(nilk_share::text("Try Nilk", Some("Nilk"))).unwrap();
    run(nilk_share::text("plain", None)).unwrap();
    assert_eq!(
        native.args::<Text>("nilk.share", "text"),
        [
            Text {
                text: "Try Nilk".into(),
                subject: Some("Nilk".into())
            },
            Text {
                text: "plain".into(),
                subject: None
            },
        ]
    );
}
