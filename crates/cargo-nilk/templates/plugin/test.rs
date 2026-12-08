//! Tests against a mock of the native side: no device needed.

use nilk::prelude::*;
use nilk_test::{MockPlatform, TestApp};
use {{lib_name}}::Platform;

#[component]
fn Greeting() -> Widget {
    let greeting = use_resource((), |()| {{lib_name}}::greet("Ada"));
    let text = match greeting.state() {
        ResourceState::Ready(g) => g,
        ResourceState::Failed(e) => format!("error {e}"),
        ResourceState::Loading => "…".to_string(),
    };
    ui! { Text(text) }
}

#[test]
fn greets_through_the_native_side() {
    let native = MockPlatform::install();
    native.on("{{channel}}", "greet", |name: String| Ok(format!("Hi {name}")));
    let mut app = TestApp::new(Greeting::new());
    app.settle();
    assert!(app.tree().contains("Hi Ada"), "{}", app.tree());
}

#[test]
fn decodes_the_platform() {
    let native = MockPlatform::install();
    native.on("{{channel}}", "platform", |()| {
        Ok(Platform { os: "Android".into(), version: "14".into() })
    });
    let got = Signal::new(None);
    let mut app = TestApp::with(move || {
        use_hook(|| spawn_then({{lib_name}}::platform(), move |p| got.set(Some(p))));
        ui! { Text("x") }
    });
    app.settle();
    assert_eq!(got.get().unwrap().unwrap().version, "14");
}

#[test]
fn ticks_reach_listeners() {
    let native = MockPlatform::install();
    let count = Signal::new(0u64);
    let mut app = TestApp::with(move || {
        use_hook(|| {{lib_name}}::on_tick(move |n| count.set(n)));
        ui! { Text("ticks {count}") }
    });
    assert!(native.listening("{{channel}}", "tick"));
    native.emit("{{channel}}", "tick", &3u64);
    app.settle();
    assert!(app.tree().contains("ticks 3"), "{}", app.tree());
}
