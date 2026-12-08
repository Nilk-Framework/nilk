//! Plugin channels against the mock native side.

use std::cell::RefCell;
use std::rc::Rc;

use nilk::plugin::{Channel, PluginError};
use nilk::prelude::*;
use nilk_test::{MockPlatform, TestApp};
use serde::{Deserialize, Serialize};

const STORE: Channel = Channel::new("test.store");

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
struct Get {
    key: String,
}

fn show<T: std::fmt::Debug>(r: ResourceState<T, PluginError>) -> String {
    match r {
        ResourceState::Loading => "loading".into(),
        ResourceState::Ready(v) => format!("ready {v:?}"),
        ResourceState::Failed(e) => format!("failed {}", e.code),
    }
}

fn app_reading(key: &'static str) -> TestApp {
    TestApp::with(move || {
        let r = use_resource(key, |key| {
            STORE.call::<_, Option<String>>("get", &Get { key: key.into() })
        });
        let s = show(r.state());
        ui! { Text(s) }
    })
}

#[test]
fn calls_return_typed_results() {
    let native = MockPlatform::install();
    native.on("test.store", "get", |args: Get| {
        Ok(if args.key == "name" {
            Some("Ada".to_string())
        } else {
            None
        })
    });
    let mut app = app_reading("name");
    app.settle();
    assert!(
        app.tree().contains(r#"ready Some(\"Ada\")"#),
        "{}",
        app.tree()
    );
    assert_eq!(native.calls(), ["test.store.get"]);
    assert_eq!(
        native.args::<Get>("test.store", "get"),
        [Get { key: "name".into() }]
    );
}

#[test]
fn native_errors_and_missing_methods_are_errors() {
    let native = MockPlatform::install();
    native.on("test.store", "get", |_: Get| -> Result<Option<String>, _> {
        Err(PluginError::new("denied", "no access"))
    });
    let mut app = app_reading("x");
    app.settle();
    assert!(app.tree().contains("failed denied"), "{}", app.tree());
    drop(app);

    let native = MockPlatform::install();
    let mut app = app_reading("x");
    app.settle();
    assert!(
        app.tree().contains("failed unimplemented"),
        "{}",
        app.tree()
    );
    drop((app, native));

    // No native side at all.
    let mut app = app_reading("x");
    app.settle();
    assert!(app.tree().contains("failed no_platform"), "{}", app.tree());
}

#[test]
fn wrong_result_types_fail_to_decode() {
    let native = MockPlatform::install();
    native.on("test.store", "get", |_: Get| Ok(42));
    let mut app = app_reading("x");
    app.settle();
    assert!(app.tree().contains("failed decode"), "{}", app.tree());
}

#[test]
fn calls_made_on_the_pool_reach_the_mock() {
    let native = MockPlatform::install();
    native.on("test.store", "set", |(k, v): (String, u32)| {
        Ok(format!("{k}={v}"))
    });
    let got = Signal::new(String::new());
    let mut app = TestApp::with(move || {
        ui! {
            Button(label: "save", on_pressed: move |_| {
                spawn_then(
                    async {
                        // Built on a pool thread, not the UI thread.
                        let r: Result<String, _> = STORE.call("set", &("n", 3u32)).await;
                        r.unwrap_or_else(|e| e.to_string())
                    },
                    move |s| got.set(s),
                );
            })
        }
    });
    app.press_button("save");
    app.settle();
    assert_eq!(got.get(), "n=3");
}

#[component]
fn Ticks(log: Log) -> Widget {
    let log = log.0.clone();
    use_hook(move || STORE.listen("tick", move |n: u32| log.borrow_mut().push(n)));
    ui! { Text("ticks") }
}

#[derive(Clone)]
struct Log(Rc<RefCell<Vec<u32>>>);
impl PartialEq for Log {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[test]
fn events_reach_listeners_until_they_unmount() {
    let native = MockPlatform::install();
    let log = Log(Rc::new(RefCell::new(Vec::new())));
    let shown = Signal::new(true);
    let l = log.clone();
    let mut app = TestApp::with(move || {
        let log = l.clone();
        if shown.get() {
            ui! { Ticks(log: log) }
        } else {
            ui! { Text("none") }
        }
    });
    assert!(native.listening("test.store", "tick"));
    native.emit("test.store", "tick", &1u32);
    native.emit("test.store", "tick", &2u32);
    native.emit("test.store", "other", &9u32);
    native.emit("test.store", "tick", &"not a number");
    app.settle();
    assert_eq!(*log.0.borrow(), [1, 2]);

    app.update(|| shown.set(false));
    assert!(!native.listening("test.store", "tick"));
    native.emit("test.store", "tick", &3u32);
    app.settle();
    assert_eq!(*log.0.borrow(), [1, 2]);
}

#[test]
fn event_streams_and_spawn_each() {
    let native = MockPlatform::install();
    let got = Rc::new(RefCell::new(Vec::new()));
    let g = got.clone();
    let mut app = TestApp::with(move || {
        let g = g.clone();
        use_hook(move || {
            let mut stream = STORE.events::<u32>("count");
            spawn_each(
                move |out| async move {
                    // The first three values, then stop.
                    for _ in 0..3 {
                        match stream.next().await {
                            Some(Ok(n)) => out.emit(n * 10),
                            _ => break,
                        }
                    }
                },
                move |n: u32| g.borrow_mut().push(n),
            )
        });
        ui! { Text("x") }
    });
    for n in 1..=4u32 {
        native.emit("test.store", "count", &n);
    }
    app.settle();
    assert_eq!(*got.borrow(), [10, 20, 30]);
    // The stream was dropped with its task: no longer listening.
    assert!(!native.listening("test.store", "count"));
}

#[test]
fn calls_reach_native_code_in_the_order_they_are_made() {
    let native = MockPlatform::install();
    native.on("test.store", "put", |_: u32| Ok(()));
    let mut app = TestApp::with(|| {
        ui! {
            Button(label: "go", on_pressed: |_| {
                // Made here, in order, then awaited each in its own task:
                // the tasks may run in any order.
                for n in 0..50u32 {
                    let call = STORE.call::<_, ()>("put", &n);
                    spawn(async move {
                        let _ = call.await;
                    });
                }
            })
        }
    });
    app.press_button("go");
    app.settle();
    assert_eq!(
        native.args::<u32>("test.store", "put"),
        (0..50).collect::<Vec<_>>()
    );
}
