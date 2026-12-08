//! nilk-url-launcher against a mock native side.

use nilk::plugin::PluginError;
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
fn reports_whether_an_app_opened_the_url() {
    let native = MockPlatform::install();
    native.on("nilk.url_launcher", "launch", |url: String| {
        Ok(url.starts_with("https:"))
    });
    assert!(run(nilk_url_launcher::launch("https://nilk.dev")).unwrap());
    assert!(!run(nilk_url_launcher::launch("nope:x")).unwrap());
    assert_eq!(
        native.args::<String>("nilk.url_launcher", "launch"),
        ["https://nilk.dev", "nope:x"]
    );
}

#[test]
fn native_errors_come_back() {
    let native = MockPlatform::install();
    native.on(
        "nilk.url_launcher",
        "launch",
        |_: String| -> Result<bool, _> { Err(PluginError::new("invalid_url", "not a URL")) },
    );
    let err = run(nilk_url_launcher::launch("::")).unwrap_err();
    assert!(err.is("invalid_url"));
}
