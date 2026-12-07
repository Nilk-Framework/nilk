//! Runs the app on Nilk's mock backend: `cargo test`.

use nilk_test::TestApp;
use {{crate_name}}::App;

#[test]
fn counts_presses() {
    let mut app = TestApp::new(App::new());
    assert!(app.tree().contains("Count: 0"));
    app.press_button("+1");
    assert!(app.tree().contains("Count: 1"));
}
