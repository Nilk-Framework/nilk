//! The demo app on the mock backend: checks that each interaction emits
//! only the operations it needs.

use nilk_counter::App;
use nilk_test::TestApp;

#[test]
fn counter_app() {
    let mut app = TestApp::new(App);
    assert_eq!(
        app.tree(),
        "View\n  View\n    Text \"Count: 0\"\n    Button \"+1\"\n    Button \"-1\"\n    \
         Button \"Reset\"\n    Text \"Taps: 0\"\n    Button \"Clear taps\"\n"
    );
    app.log();

    app.tap_button("+1");
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "set_text #3 \"Count: 1\"",
            "set_prop #6 enabled=true",
            "set_text #7 \"Taps: 1\"",
            "set_prop #8 enabled=true",
            "create #9 Text",
            "set_text #9 \"#1: +1\"",
            "insert #2 <- #9 @6",
        ]
    );

    for _ in 0..5 {
        app.tap_button("+1");
    }
    assert!(
        app.tree().contains("That's a lot of taps!"),
        "{}",
        app.tree()
    );

    app.log();
    // 6 -> 5: the message goes away; one list row is added at the top.
    app.tap_button("-1");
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
    assert!(!app.tree().contains("That's a lot of taps!"));

    app.tap_button("Reset");
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "set_text #3 \"Count: 0\"",
            "set_prop #6 enabled=false",
            "set_text #7 \"Taps: 8\"",
            "create #17 Text",
            "set_text #17 \"#8: reset\"",
            "insert #2 <- #17 @6",
        ]
    );

    app.tap_button("Clear taps");
    let log = app.log();
    assert_eq!(
        log.iter().filter(|op| op.starts_with("destroy ")).count(),
        8,
        "{log:#?}"
    );
    assert!(
        app.tree().ends_with("Button \"Clear taps\"\n"),
        "{}",
        app.tree()
    );
}
