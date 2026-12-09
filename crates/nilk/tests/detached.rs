//! The core run as on its own thread (Stage 3): changes go out in one
//! detached buffer per call, and the platform measures controls and
//! screens afterwards, on its thread. The native result must be the same
//! as with the core on the main thread.

use nilk::prelude::*;
use nilk_test::{BAR_HEIGHT, TestApp};

#[derive(Clone, PartialEq, Debug)]
enum Route {
    Home,
}

#[component]
fn Form() -> Widget {
    let label = use_signal(|| String::from("Go"));
    let enabled = use_signal(|| true);
    let label_text = label.get();
    ui! {
        Column(children: [
            Text("Title"),
            Button(
                label: label_text,
                on_pressed: enabled.get().then(|| EventHandler::new(move |_: PressEvent| {
                    label.set("A much longer label".into());
                })),
            ),
            Button(label: "toggle", on_pressed: move |_| enabled.update(|e| *e = !*e)),
            TextField(value: "x"),
        ])
    }
}

#[component]
fn Screens() -> Widget {
    ui! {
        Navigator(
            initial: Route::Home,
            header: true,
            builder: |_: &Route| ui! {
                Column(children: [Text("Home"), Button(label: "ok", on_pressed: |_| {})])
            },
        )
    }
}

/// The tree `f` leaves, with the core on the main thread (on a thread of
/// its own: one `VirtualDom` per thread).
fn attached(f: impl FnOnce(TestApp) -> String + Send + 'static, root: fn() -> Widget) -> String {
    std::thread::spawn(move || f(TestApp::new(root())))
        .join()
        .unwrap()
}

#[test]
fn controls_end_where_they_would_on_the_main_thread() {
    let expected = attached(|app| app.tree(), || Form::new().into());
    let detached = TestApp::detached(Form::new());
    assert_eq!(detached.tree(), expected);
}

fn press_go(mut app: TestApp) -> String {
    let go = app.button("Go");
    app.press(go);
    app.flush();
    app.tree()
}

#[test]
fn a_new_label_is_measured_and_laid_out_again() {
    let expected = attached(press_go, || Form::new().into());
    let tree = press_go(TestApp::detached(Form::new()));
    assert!(tree.contains("A much longer label"));
    assert_eq!(tree, expected);
}

#[test]
fn a_change_that_keeps_the_size_moves_nothing() {
    let mut app = TestApp::detached(Form::new());
    app.log();
    let toggle = app.button("toggle");
    app.press(toggle);
    app.flush();
    // Disabling "Go" forgets its size: the old one stands in until the
    // new measurement, which is the same, so no frame is sent.
    let log = app.diff_log();
    assert!(
        log.iter().all(|op| !op.starts_with("frame")),
        "frames sent: {log:?}"
    );
}

#[test]
fn screens_get_their_insets_after_the_platform_reports_them() {
    let expected = attached(|app| app.tree(), || Screens::new().into());
    let detached = TestApp::detached(Screens::new());
    assert_eq!(detached.tree(), expected);
    let home = detached.text_node("Home");
    // Below the header, as on the main thread.
    assert_eq!(detached.frame(home).y, BAR_HEIGHT);
}
