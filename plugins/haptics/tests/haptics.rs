//! nilk-haptics against a mock native side.

use nilk::prelude::*;
use nilk_haptics::{Impact, Notification};
use nilk_test::{MockPlatform, TestApp};

#[test]
fn handlers_fire_and_forget() {
    let native = MockPlatform::install();
    native.on("nilk.haptics", "impact", |_: String| Ok(()));
    native.on("nilk.haptics", "selection", |()| Ok(()));
    // No "notification" handler: it fails, and that is only logged.
    let mut app = TestApp::with(|| {
        ui! {
            Column(children: [
                Button(label: "tap", on_pressed: |_| nilk_haptics::impact(Impact::Heavy)),
                Button(label: "tick", on_pressed: |_| nilk_haptics::selection()),
                Button(label: "done", on_pressed: |_| nilk_haptics::notification(Notification::Success)),
            ])
        }
    });
    app.press_button("tap");
    app.press_button("tick");
    app.press_button("done");
    app.settle();
    assert_eq!(
        native.calls(),
        [
            "nilk.haptics.impact",
            "nilk.haptics.selection",
            "nilk.haptics.notification"
        ]
    );
    assert_eq!(native.args::<String>("nilk.haptics", "impact"), ["heavy"]);
    assert_eq!(
        native.args::<String>("nilk.haptics", "notification"),
        ["success"]
    );
}
