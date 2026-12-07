//! The demo on the mock backend: each interaction emits only the ops it
//! needs, and the `ui!` and builder versions behave identically.

use nilk::Widget;
use nilk_counter::{builders, ui_syntax};
use nilk_test::TestApp;

/// Runs a fixed script of presses and returns the full op log.
fn script(root: Widget) -> Vec<String> {
    let mut app = TestApp::new(root);
    let mut all = app.log();
    let mut step = |app: &mut TestApp, label: &str| {
        app.press_button(label);
        all.extend(app.log());
    };
    for _ in 0..6 {
        step(&mut app, "+1");
    }
    step(&mut app, "-1");
    step(&mut app, "Reset");
    step(&mut app, "Clear presses");
    all
}

#[test]
fn ui_and_builder_versions_emit_identical_ops() {
    let a = script(ui_syntax::App::new().into());
    let b = script(builders::App::new().into());
    assert_eq!(a, b);
}

#[test]
fn counter_app() {
    let mut app = TestApp::new(ui_syntax::App::new());
    assert_eq!(
        app.tree(),
        "View\n  Text \"Count: 0\" [148,0 64x20]\n  Button \"+1\" [156,20 48x40]\n  \
         Button \"-1\" [156,60 48x40]\n  Button \"Reset\" [144,100 72x40]\n  \
         Text \"Presses: 0\" [140,140 80x20]\n  Button \"Clear presses\" [112,160 136x40]\n"
    );
    app.log();

    // Ids are one higher than in Phase 2: SafeArea adds a (layout-only)
    // Padding element above the Column.
    app.press_button("+1");
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "set_text #4 \"Count: 1\"",
            "set_prop #7 enabled=true",
            "set_text #8 \"Presses: 1\"",
            "set_prop #9 enabled=true",
            "create #10 Text",
            "set_text #10 \"#1: +1\"",
            "insert #1 <- #10 @6",
            // Only the new row needs a frame: nothing else moved.
            "frame #10 156,200 48x20",
        ]
    );

    for _ in 0..5 {
        app.press_button("+1");
    }
    assert!(
        app.tree().contains("That's a lot of presses!"),
        "{}",
        app.tree()
    );

    app.log();
    // 6 -> 5: the message goes away; one list row is added at the top.
    app.press_button("-1");
    let log = app.log();
    assert_eq!(
        log.iter().filter(|op| op.starts_with("destroy ")).count(),
        1,
        "{log:#?}"
    );
    assert_eq!(
        log.iter().filter(|op| op.starts_with("create ")).count(),
        1,
        "{log:#?}"
    );

    app.press_button("Reset");
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "set_text #4 \"Count: 0\"",
            "set_prop #7 enabled=false",
            "set_text #8 \"Presses: 8\"",
            "create #18 Text",
            "set_text #18 \"#8: reset\"",
            "insert #1 <- #18 @6",
        ]
    );

    app.press_button("Clear presses");
    let log = app.log();
    assert_eq!(
        log.iter().filter(|op| op.starts_with("destroy ")).count(),
        8,
        "{log:#?}"
    );
    assert!(
        app.shape().ends_with("Button \"Clear presses\"\n"),
        "{}",
        app.tree()
    );
}
