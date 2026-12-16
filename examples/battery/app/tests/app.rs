//! Runs the app on Nilk's mock backend: `cargo test`.

use battery_app::App;
use nilk_test::{MockPlatform, TestApp};

#[test]
fn shows_the_level_and_charging() {
    let native = MockPlatform::install();
    native.on("nilk_battery", "level", |()| Ok(0.64f64));
    native.on("nilk_battery", "is_charging", |()| Ok(true));
    let mut app = TestApp::new(App::new());
    app.settle();
    assert!(app.tree().contains("64%"), "{}", app.tree());
    assert!(app.tree().contains("Charging"), "{}", app.tree());
}
