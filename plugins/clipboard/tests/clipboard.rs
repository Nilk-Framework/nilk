//! nilk-clipboard against a mock native clipboard.

use std::sync::{Arc, Mutex};

use nilk_test::MockPlatform;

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

#[test]
fn copies_and_pastes() {
    let native = MockPlatform::install();
    let clip = Arc::new(Mutex::new(None::<String>));
    let c = clip.clone();
    native.on("nilk.clipboard", "get_text", move |()| {
        Ok(c.lock().unwrap().clone())
    });
    let c = clip.clone();
    native.on("nilk.clipboard", "set_text", move |text: String| {
        *c.lock().unwrap() = Some(text);
        Ok(())
    });
    assert_eq!(run(nilk_clipboard::get_text()).unwrap(), None);
    let text = String::from("héllo 👋");
    run(nilk_clipboard::set_text(&text)).unwrap();
    assert_eq!(
        run(nilk_clipboard::get_text()).unwrap().as_deref(),
        Some("héllo 👋")
    );
    assert_eq!(
        native.calls(),
        [
            "nilk.clipboard.get_text",
            "nilk.clipboard.set_text",
            "nilk.clipboard.get_text"
        ]
    );
}
