//! Tests against a mock of the native side: no device needed.

use nilk::prelude::*;
use nilk_battery::use_battery;
use nilk_test::{MockPlatform, TestApp};
use serde::Serialize;

const CHANNEL: &str = "nilk_battery";

/// What the native side sends: Kotlin and Swift have no `f32`, so the level
/// is a `Double`.
#[derive(Serialize)]
struct Native {
    level: f64,
    charging: bool,
}

#[component]
fn Status() -> Widget {
    let text = match use_battery() {
        Some(b) if b.charging => format!("{:.0}% charging", b.level * 100.0),
        Some(b) => format!("{:.0}%", b.level * 100.0),
        None => "…".to_string(),
    };
    ui! { Text(text) }
}

#[test]
fn reads_the_level_and_charging() {
    let native = MockPlatform::install();
    native.on(CHANNEL, "level", |()| Ok(0.42f64));
    native.on(CHANNEL, "is_charging", |()| Ok(true));
    let got = Signal::new(None);
    let mut app = TestApp::with(move || {
        use_hook(|| {
            let both = async {
                (
                    nilk_battery::level().await,
                    nilk_battery::is_charging().await,
                )
            };
            spawn_then(both, move |b| got.set(Some(b)))
        });
        ui! { Text("x") }
    });
    app.settle();
    let (level, charging) = got.get().unwrap();
    assert_eq!((level.unwrap(), charging.unwrap()), (0.42, true));
}

#[test]
fn use_battery_starts_with_the_state_and_follows_changes() {
    let native = MockPlatform::install();
    native.on(CHANNEL, "level", |()| Ok(0.8f64));
    native.on(CHANNEL, "is_charging", |()| Ok(false));
    let mut app = TestApp::new(Status::new());
    app.settle();
    assert!(native.listening(CHANNEL, "change"));
    assert!(app.tree().contains("80%"), "{}", app.tree());

    native.emit(
        CHANNEL,
        "change",
        &Native {
            level: 0.81,
            charging: true,
        },
    );
    app.settle();
    assert!(app.tree().contains("81% charging"), "{}", app.tree());
}

#[test]
fn a_change_before_the_first_answer_wins() {
    let native = MockPlatform::install();
    let level = native.hold(CHANNEL, "level");
    native.on(CHANNEL, "is_charging", |()| Ok(false));
    let mut app = TestApp::new(Status::new());
    app.settle();
    assert!(app.tree().contains("…"), "{}", app.tree());

    native.emit(
        CHANNEL,
        "change",
        &Native {
            level: 0.5,
            charging: true,
        },
    );
    app.settle();
    level.next().reply(Ok(0.4f64));
    app.settle();
    assert!(app.tree().contains("50% charging"), "{}", app.tree());
}

#[test]
fn unmounting_stops_listening() {
    let native = MockPlatform::install();
    native.on(CHANNEL, "level", |()| Ok(1.0f64));
    native.on(CHANNEL, "is_charging", |()| Ok(true));
    let shown = Signal::new(true);
    let mut app = TestApp::with(move || {
        if shown.get() {
            ui! { Status() }
        } else {
            ui! { Text("gone") }
        }
    });
    app.settle();
    assert!(native.listening(CHANNEL, "change"));
    shown.set(false);
    app.settle();
    assert!(!native.listening(CHANNEL, "change"));
}
