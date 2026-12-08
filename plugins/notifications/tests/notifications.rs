//! nilk-notifications against a mock native side.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nilk::plugin::PluginError;
use nilk::prelude::*;
use nilk_notifications::{Notification, Tap};
use nilk_test::{MockPlatform, TestApp};
use serde::{Deserialize, Serialize};

/// Runs `future` in a task of a test app and returns its output.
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
    out.borrow_mut().take().expect("the task finished")
}

/// A notification as the native side gets it.
#[derive(Deserialize, Debug, PartialEq)]
struct Native {
    id: u32,
    title: String,
    body: String,
    payload: Option<String>,
}

#[derive(Deserialize, Debug)]
struct Schedule {
    notification: Native,
    at: u64,
}

#[test]
fn show_sends_the_notification() {
    let native = MockPlatform::install();
    native.on("nilk.notifications", "show", |_: Native| Ok(()));
    let n = Notification::new(7, "Hi", "There").payload("note:7");
    run(nilk_notifications::show(&n)).unwrap();
    assert_eq!(
        native.args::<Native>("nilk.notifications", "show"),
        [Native {
            id: 7,
            title: "Hi".into(),
            body: "There".into(),
            payload: Some("note:7".into()),
        }]
    );
}

#[test]
fn schedule_in_sends_an_epoch_time() {
    let native = MockPlatform::install();
    native.on("nilk.notifications", "schedule", |_: Schedule| Ok(()));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let n = Notification::new(1, "Later", "");
    run(nilk_notifications::schedule_in(&n, Duration::from_secs(60))).unwrap();
    let past = SystemTime::UNIX_EPOCH - Duration::from_secs(1);
    run(nilk_notifications::schedule_at(&n, past)).unwrap();
    let sent = native.args::<Schedule>("nilk.notifications", "schedule");
    assert_eq!(sent[0].notification.id, 1);
    assert_eq!(sent[0].notification.payload, None);
    let delta = sent[0].at - now;
    assert!((60_000..65_000).contains(&delta), "{delta}");
    // Before the epoch: 0, "now".
    assert_eq!(sent[1].at, 0);
}

#[test]
fn cancel_and_pending() {
    let native = MockPlatform::install();
    native.on("nilk.notifications", "cancel", |_: u32| Ok(()));
    native.on("nilk.notifications", "cancel_all", |()| Ok(()));
    native.on("nilk.notifications", "pending", |()| Ok(vec![1u32, 3]));
    run(nilk_notifications::cancel(3)).unwrap();
    run(nilk_notifications::cancel_all()).unwrap();
    assert_eq!(run(nilk_notifications::pending()).unwrap(), [1, 3]);
    assert_eq!(native.args::<u32>("nilk.notifications", "cancel"), [3]);
}

#[test]
fn not_allowed() {
    let native = MockPlatform::install();
    native.on("nilk.notifications", "show", |_: Native| -> Result<(), _> {
        Err(PluginError::new(
            nilk_notifications::NOT_ALLOWED,
            "off in settings",
        ))
    });
    let err = run(nilk_notifications::show(&Notification::new(1, "a", "b"))).unwrap_err();
    assert!(err.is(nilk_notifications::NOT_ALLOWED), "{err}");
}

#[derive(Serialize)]
struct NativeTap {
    id: u32,
    payload: Option<&'static str>,
}

#[component]
fn Taps() -> Widget {
    let last = use_signal(|| None::<Tap>);
    use_hook(move || nilk_notifications::on_tap(move |tap| last.set(Some(tap))));
    let text = match last.get() {
        Some(t) => format!("tapped {} {}", t.id, t.payload.unwrap_or_default()),
        None => "no tap".into(),
    };
    ui! { Text(text) }
}

#[test]
fn taps_reach_the_component_while_it_is_mounted() {
    let native = MockPlatform::install();
    let shown = Signal::new(true);
    let mut app = TestApp::with(move || {
        if shown.get() {
            ui! { Taps() }
        } else {
            ui! { Text("none") }
        }
    });
    app.settle();
    assert!(native.listening("nilk.notifications", "tap"));
    native.emit(
        "nilk.notifications",
        "tap",
        &NativeTap {
            id: 4,
            payload: Some("note:4"),
        },
    );
    app.settle();
    assert!(app.tree().contains("tapped 4 note:4"), "{}", app.tree());
    app.update(|| shown.set(false));
    assert!(!native.listening("nilk.notifications", "tap"));
}
