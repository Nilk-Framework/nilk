//! Button, GestureDetector, TextField and Image on the mock backend, in both
//! syntaxes.

use nilk::prelude::*;
use nilk::{Event, EventKind, NodeKind, PropValue, Rect, Size};
use nilk_test::TestApp;

// ---------------------------------------------------------------------------
// Button

#[test]
fn on_pressed_none_disables_the_button() {
    let enabled = Signal::new(false);
    let mut presses = Signal::new(0);
    let mut app = TestApp::with(move || {
        let handler = enabled().then(|| EventHandler::new(move |_: PressEvent| presses += 1));
        Button::new().label("Go").on_pressed(handler).into()
    });
    let go = app.button("Go");
    assert_eq!(
        app.backend.prop(go, "enabled"),
        Some(&PropValue::Bool(false))
    );
    assert!(!app.backend.listens(go, EventKind::Press));
    app.log();

    // Some(handler): the prop goes back to the native default (enabled).
    app.update(|| enabled.set(true));
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "set_prop #2 enabled=unset",
            "listen #2 Press on"
        ]
    );
    app.press_button("Go");
    assert_eq!(presses.get(), 1);

    app.update(|| enabled.set(false));
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "set_prop #2 enabled=false",
            "listen #2 Press off"
        ]
    );
}

#[test]
fn on_pressed_takes_a_closure_or_a_handler() {
    let mut count = Signal::new(0);
    let handler = EventHandler::new(move |_: PressEvent| count += 10);
    let mut app = TestApp::new(Column::new().children(widgets![
        Button::new().label("a").on_pressed(move |_| count += 1),
        Button::new().label("b").on_pressed(handler.clone()),
        Button::new().label("c").on_pressed(Some(handler)),
    ]));
    for label in ["a", "b", "c"] {
        app.press_button(label);
    }
    assert_eq!(count.get(), 21);
}

// ---------------------------------------------------------------------------
// GestureDetector

#[test]
fn gesture_detector_reports_taps_and_drags() {
    let taps = Signal::new(Vec::<(f32, f32)>::new());
    let dragged = Signal::new((0.0f32, 0.0f32));
    let ended = Signal::new(false);
    let mut app = TestApp::with(move || {
        Center::new()
            .child(
                GestureDetector::new()
                    .on_tap(move |t: TapEvent| {
                        taps.update(|v| v.push((t.local_position.dx, t.local_position.dy)))
                    })
                    .on_pan_update(move |d: DragEvent| {
                        dragged.update(|(x, y)| {
                            *x += d.delta.dx;
                            *y += d.delta.dy;
                        })
                    })
                    .on_pan_end(move |_| ended.set(true))
                    .child(SizedBox::new().width(100).height(50)),
            )
            .into()
    });
    let detector = app.nth(NodeKind::View, 1);
    // A native view that hugs its child, with one listener per handler.
    assert_eq!(app.frame(detector), Rect::new(130.0, 295.0, 100.0, 50.0));
    for kind in [EventKind::Tap, EventKind::PanUpdate, EventKind::PanEnd] {
        assert!(app.backend.listens(detector, kind), "{kind:?}");
    }
    assert!(!app.backend.listens(detector, EventKind::DoubleTap));
    assert!(!app.backend.listens(detector, EventKind::PanStart));

    app.tap(detector, 10.0, 20.0);
    assert_eq!(taps.get(), [(10.0, 20.0)]);
    app.drag(detector, &[(5.0, 0.0), (5.0, -3.0)]);
    assert_eq!(dragged.get(), (10.0, -3.0));
    assert!(ended.get());
}

#[test]
fn gesture_handlers_are_added_and_removed() {
    let on = Signal::new(true);
    let mut app = TestApp::with(move || {
        GestureDetector::new()
            .on_double_tap(on().then(|| EventHandler::new(|_: TapEvent| {})))
            .on_long_press(|_| {})
            .child(Text::new("x"))
            .into()
    });
    app.log();
    app.update(|| on.set(false));
    assert_eq!(app.diff_log(), ["request_flush", "listen #2 DoubleTap off"]);
    app.update(|| on.set(true));
    assert_eq!(app.diff_log(), ["request_flush", "listen #2 DoubleTap on"]);
}

// ---------------------------------------------------------------------------
// TextField

#[component]
fn Controlled(upper: bool) -> Widget {
    let text = use_signal(String::new);
    let submitted = use_signal(String::new);
    Column::new()
        .children(widgets![
            TextField::new()
                .value(text())
                .decoration(InputDecoration::new().hint_text("Email"))
                .keyboard_type(TextInputType::EmailAddress)
                .on_changed(move |s: String| {
                    // Digits are rejected.
                    if !s.chars().any(|c| c.is_ascii_digit()) {
                        text.set(if upper { s.to_uppercase() } else { s })
                    }
                })
                .on_submitted(move |s| submitted.set(s)),
            text!("[{text}] [{submitted}]"),
        ])
        .into()
}

#[test]
fn typing_is_not_echoed_back() {
    let mut app = TestApp::new(Controlled::new().upper(false));
    let field = app.field(0);
    assert!(
        app.diff_log()
            .contains(&"set_prop #3 hint=\"Email\"".to_string()),
        "the hint is a prop"
    );
    assert_eq!(
        app.backend.prop(field, "keyboard"),
        Some(&PropValue::Int(4))
    );

    app.type_text(field, "ab");
    // The label changes; the field already shows "ab".
    assert_eq!(app.diff_log(), ["request_flush", "set_text #4 \"[ab] []\""]);
    app.submit(field);
    assert_eq!(app.backend.text(app.text_node("[ab] [ab]")), "[ab] [ab]");
}

#[test]
fn a_value_the_app_changes_or_rejects_is_sent() {
    let mut app = TestApp::new(Controlled::new().upper(true));
    let field = app.field(0);
    app.log();

    // Changed: the field gets the app's value.
    app.type_text(field, "ab");
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "set_prop #3 value=\"AB\"",
            "set_text #4 \"[AB] []\""
        ]
    );

    // Rejected: nothing re-renders, and the field is put back.
    app.type_text(field, "AB1");
    assert_eq!(app.diff_log(), ["set_prop #3 value=\"AB\""]);
    assert_eq!(
        app.backend.prop(field, "value"),
        Some(&PropValue::Str("AB".into()))
    );
}

#[test]
fn an_uncontrolled_field_keeps_its_text() {
    let seen = Signal::new(String::new());
    let mut app = TestApp::new(TextField::new().on_changed(move |s| seen.set(s)));
    let field = app.field(0);
    app.log();
    app.type_text(field, "hi");
    assert_eq!(seen.get(), "hi");
    assert_eq!(app.diff_log(), Vec::<String>::new());
}

#[test]
fn text_fields_fill_the_width() {
    let app = TestApp::new(Column::new().children(widgets![
        TextField::new(),
        TextField::new().max_lines(3),
        Row::new().children(widgets![
            Text::new("a"),
            Expanded::new().child(TextField::new())
        ]),
    ]));
    assert_eq!(app.frame(app.field(0)), Rect::new(0.0, 0.0, 360.0, 48.0));
    assert_eq!(app.frame(app.field(1)), Rect::new(0.0, 48.0, 360.0, 144.0));
    assert_eq!(app.frame(app.field(2)), Rect::new(8.0, 192.0, 352.0, 48.0));
}

// ---------------------------------------------------------------------------
// Image

#[test]
fn an_image_takes_its_natural_size_once_loaded() {
    let mut app = TestApp::new(Center::new().child(Image::asset("logo.png").fit(BoxFit::Cover)));
    let image = app.nth(NodeKind::Image, 0);
    assert_eq!(
        app.backend.prop(image, "src"),
        Some(&PropValue::Str("asset:logo.png".into()))
    );
    assert_eq!(app.backend.prop(image, "fit"), Some(&PropValue::Int(2)));
    assert_eq!(app.frame(image), Rect::new(180.0, 320.0, 0.0, 0.0));
    assert!(app.backend.listens(image, EventKind::ImageLoad));

    app.send(image, Event::ImageLoaded(Size::new(100, 50)));
    assert_eq!(app.frame(image), Rect::new(130.0, 295.0, 100.0, 50.0));

    // Larger than the window: scaled down, keeping the aspect ratio.
    app.send(image, Event::ImageLoaded(Size::new(720, 100)));
    assert_eq!(app.frame(image), Rect::new(0.0, 295.0, 360.0, 50.0));
}

#[test]
fn an_image_with_a_size_keeps_it() {
    let mut app =
        TestApp::new(Center::new().child(Image::network("https://x/a.jpg").width(80).height(60)));
    let image = app.nth(NodeKind::Image, 0);
    assert_eq!(app.frame(image), Rect::new(140.0, 290.0, 80.0, 60.0));
    app.send(image, Event::ImageLoaded(Size::new(400, 400)));
    assert_eq!(app.frame(image), Rect::new(140.0, 290.0, 80.0, 60.0));
    drop(app);

    // Only the width: the height follows the aspect ratio.
    let mut app = TestApp::new(Center::new().child(Image::network("https://x/b.jpg").width(80)));
    let image = app.nth(NodeKind::Image, 0);
    app.send(image, Event::ImageLoaded(Size::new(400, 200)));
    assert_eq!(app.frame(image), Rect::new(140.0, 300.0, 80.0, 40.0));
}

fn photo() -> Image {
    Image::network("https://x/p.jpg")
        .width(100)
        .height(100)
        .placeholder(Text::new("..."))
        .error_builder(|e| Text::new(format!("failed: {e}")))
}

#[test]
fn placeholder_then_image_or_error() {
    let mut app = TestApp::new(Center::new().child(photo()));
    let image = app.nth(NodeKind::Image, 0);
    assert_eq!(
        app.shape(),
        "View\n  Image \"https://x/p.jpg\"\n  Text \"...\"\n"
    );
    // The placeholder is centred over the image's box (frames are in the
    // root view: the Stack has no native view).
    assert_eq!(app.frame(image), Rect::new(130.0, 270.0, 100.0, 100.0));
    assert_eq!(
        app.frame(app.text_node("...")),
        Rect::new(168.0, 310.0, 24.0, 20.0)
    );

    app.send(image, Event::ImageLoaded(Size::new(10, 10)));
    assert_eq!(app.shape(), "View\n  Image \"https://x/p.jpg\"\n");
    drop(app);

    let mut app = TestApp::new(Center::new().child(photo()));
    let image = app.nth(NodeKind::Image, 0);
    app.log();
    app.send(image, Event::ImageFailed("404".into()));
    // The native image stays; only the overlay changes.
    assert_eq!(
        app.shape(),
        "View\n  Image \"https://x/p.jpg\"\n  Text \"failed: 404\"\n"
    );
    assert!(!app.diff_log().iter().any(|op| op.contains("destroy #2")));
}

#[test]
fn a_new_src_starts_loading_again() {
    let src = Signal::new("a".to_string());
    let mut app = TestApp::with(move || {
        Image::network(src())
            .placeholder(Text::new("loading"))
            .into()
    });
    let image = app.nth(NodeKind::Image, 0);
    app.send(image, Event::ImageLoaded(Size::new(10, 10)));
    assert_eq!(app.shape(), "View\n  Image \"a\"\n");
    app.update(|| src.set("b".into()));
    assert_eq!(app.shape(), "View\n  Image \"b\"\n  Text \"loading\"\n");
    assert_eq!(
        app.nth(NodeKind::Image, 0),
        image,
        "the native view is kept"
    );
}

// ---------------------------------------------------------------------------
// Both syntaxes

#[component]
fn FormUi(name: String) -> Widget {
    let text = use_signal(|| name.clone());
    let mut taps = use_signal(|| 0);
    ui! {
        Column(children: [
            GestureDetector(
                on_tap: move |_| taps += 1,
                on_long_press: None,
                child: Text("taps: {taps}"),
            ),
            TextField(
                value: text(),
                on_changed: move |s| text.set(s),
                decoration: InputDecoration::new().hint_text("Name"),
                obscure_text: true,
                text_input_action: TextInputAction::Next,
            ),
            Image::network("https://x/a.png", width: 40, height: 40, fit: BoxFit::Contain),
            Image::asset("b.png", placeholder: SizedBox(width: 10, height: 10)),
            Button(label: "Save", on_pressed: None),
        ])
    }
}

#[component]
fn FormBuilders(name: String) -> Widget {
    let text = use_signal(|| name.clone());
    let mut taps = use_signal(|| 0);
    Column::new()
        .children(widgets![
            GestureDetector::new()
                .on_tap(move |_| taps += 1)
                .on_long_press(None)
                .child(text!("taps: {taps}")),
            TextField::new()
                .value(text())
                .on_changed(move |s| text.set(s))
                .decoration(InputDecoration::new().hint_text("Name"))
                .obscure_text(true)
                .text_input_action(TextInputAction::Next),
            Image::network("https://x/a.png")
                .width(40)
                .height(40)
                .fit(BoxFit::Contain),
            Image::asset("b.png").placeholder(SizedBox::new().width(10).height(10)),
            Button::new().label("Save").on_pressed(None),
        ])
        .into()
}

#[test]
fn interactive_widgets_are_identical_in_both_syntaxes() {
    let run = |root: Widget| {
        let mut app = TestApp::new(root);
        let mut log = app.log();
        let detector = app.nth(NodeKind::View, 1);
        app.tap(detector, 1.0, 1.0);
        app.type_text(app.field(0), "Ada L");
        app.send(
            app.nth(NodeKind::Image, 1),
            Event::ImageLoaded(Size::new(30, 20)),
        );
        log.extend(app.log());
        (log, app.tree())
    };
    let (ui_log, ui_tree) = run(FormUi::new().name("Ada").into());
    let (b_log, b_tree) = run(FormBuilders::new().name("Ada").into());
    assert_eq!(ui_log, b_log);
    assert_eq!(ui_tree, b_tree);
    assert!(ui_tree.contains("Text \"taps: 1\""), "{ui_tree}");
    assert!(ui_tree.contains("TextField \"Ada L\""), "{ui_tree}");
    assert!(
        ui_log.contains(&"set_prop #5 obscure=true".to_string()),
        "{ui_log:#?}"
    );
}
