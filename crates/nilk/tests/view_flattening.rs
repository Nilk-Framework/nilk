//! View flattening: views that paint, clip and hear nothing get no native
//! view; they get one when they need it and lose it when they don't.

use nilk::prelude::*;
use nilk::{EventKind, NodeKind, Rect};
use nilk_test::TestApp;

/// Native views made by `View`-kind widgets (the root view aside).
fn views(app: &TestApp) -> usize {
    app.backend.all(NodeKind::View).len() - 1
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

/// What a fresh mount of `render` shows (another thread: one VirtualDom
/// per thread).
fn fresh_tree(render: fn(bool) -> Widget, state: bool) -> String {
    std::thread::spawn(move || TestApp::with(move || render(state)).backend.tree())
        .join()
        .unwrap()
}

#[test]
fn a_container_that_paints_nothing_has_no_view() {
    let app = TestApp::new(Column::new().children(widgets![
        Container::new()
            .padding(EdgeInsets::all(10))
            .child(Text::new("abc")),
        Container::new()
            .padding(EdgeInsets::all(10))
            .color(Colors::BLUE)
            .child(Text::new("blue")),
    ]));
    // One view: the blue one.
    assert_eq!(views(&app), 1, "{}", app.backend.tree());
    // The flattened container's offset goes to its child, now placed in
    // the root view; the blue one's child sits inside it.
    assert_eq!(
        app.frame(app.text_node("abc")),
        rect(168.0, 10.0, 24.0, 20.0)
    );
    assert_eq!(
        app.frame(app.text_node("blue")),
        rect(10.0, 10.0, 32.0, 20.0)
    );
}

#[test]
fn neutral_styles_and_layout_listeners_need_no_view() {
    let app = TestApp::new(Column::new().children(widgets![
        Container::new().color(Colors::TRANSPARENT).child(Text::new("a")),
        Opacity::new().opacity(1.0).child(Text::new("b")),
        DecoratedBox::new()
            .decoration(BoxDecoration::new())
            .child(Text::new("c")),
        GestureDetector::new().child(Text::new("d")),
    ]));
    assert_eq!(views(&app), 0, "{}", app.backend.tree());

    // What the platform needs to see does get a view.
    let app = std::thread::spawn(|| {
        TestApp::new(Column::new().children(widgets![
            Opacity::new().opacity(0.5).child(Text::new("a")),
            ClipRRect::new()
                .border_radius(BorderRadius::circular(4))
                .child(Text::new("b")),
            GestureDetector::new().on_tap(|_| {}).child(Text::new("c")),
        ]))
        .backend
        .all(NodeKind::View)
        .len()
            - 1
    })
    .join()
    .unwrap();
    assert_eq!(app, 3);
}

fn card(blue: bool) -> Widget {
    let mut c = Container::new().padding(EdgeInsets::all(8));
    if blue {
        c = c.color(Colors::BLUE);
    }
    Column::new()
        .children(widgets![
            Text::new("before"),
            c.child(Row::new().children(widgets![Text::new("x"), Text::new("y")])),
            Text::new("after"),
        ])
        .into()
}

#[test]
fn a_view_is_created_when_needed_and_destroyed_when_not() {
    let blue = Signal::new(false);
    let mut app = TestApp::with(move || card(blue()));
    assert_eq!(views(&app), 0);
    let shown = app.backend.tree();
    app.log();

    // Promoted: a view takes the children's place, and they move into it.
    app.update(|| blue.set(true));
    assert_eq!(views(&app), 1);
    assert_eq!(app.backend.tree(), fresh_tree(card, true));
    let log = app.log();
    assert!(
        log.iter()
            .any(|l| l.starts_with("create #") && l.ends_with("View")),
        "{log:#?}"
    );

    // Demoted: the children go back to the root view.
    app.update(|| blue.set(false));
    assert_eq!(views(&app), 0);
    assert_eq!(app.backend.tree(), shown);
    assert_eq!(app.backend.tree(), fresh_tree(card, false));
}

#[test]
fn flattened_children_keep_their_order_among_siblings() {
    let blue = Signal::new(false);
    let mut app = TestApp::with(move || card(blue()));
    let order = |app: &TestApp| {
        let root = app.backend.parent(app.text_node("before")).unwrap();
        app.backend
            .children(root)
            .iter()
            .map(|&c| match app.backend.text(c) {
                "" => "view".to_string(),
                t => t.to_string(),
            })
            .collect::<Vec<_>>()
    };
    // Z-order (and the order assistive tech reads) is the tree's order.
    assert_eq!(order(&app), ["before", "x", "y", "after"]);
    app.update(|| blue.set(true));
    assert_eq!(order(&app), ["before", "view", "after"]);
    app.update(|| blue.set(false));
    assert_eq!(order(&app), ["before", "x", "y", "after"]);
}

#[test]
fn a_tap_handler_gives_a_view_that_receives_taps() {
    let taps = Signal::new(0);
    let listening = Signal::new(false);
    let mut app = TestApp::with(move || {
        let mut g = GestureDetector::new();
        if listening() {
            g = g.on_tap(move |_| taps.set(taps() + 1));
        }
        g.child(Text::new(format!("taps {}", taps()))).into()
    });
    assert_eq!(views(&app), 0);
    app.update(|| listening.set(true));
    let view = app.nth(NodeKind::View, 1);
    assert!(app.backend.listens(view, EventKind::Tap));
    app.tap(view, 1.0, 1.0);
    assert!(
        app.backend.tree().contains("taps 1"),
        "{}",
        app.backend.tree()
    );
}

#[test]
fn flattening_can_be_turned_off() {
    nilk::debug::set_view_flattening(false);
    let app = TestApp::new(
        Container::new()
            .padding(EdgeInsets::all(4))
            .child(Text::new("a")),
    );
    assert_eq!(views(&app), 1);
}

#[test]
fn builders_ui_and_rsx_views_flatten_alike() {
    fn builder() -> Widget {
        Container::new()
            .padding(EdgeInsets::all(4))
            .child(Text::new("a"))
            .into()
    }
    fn with_ui() -> Widget {
        ui! { Container(padding: EdgeInsets::all(4), child: Text("a")) }
    }
    fn with_rsx() -> Widget {
        rsx! { <View style={Style::new().padding(4)}><Text>"a"</Text></View> }
    }
    let tree = |f: fn() -> Widget, flatten: bool| {
        std::thread::spawn(move || {
            nilk::debug::set_view_flattening(flatten);
            TestApp::new(f()).backend.tree()
        })
        .join()
        .unwrap()
    };
    let b = tree(builder, true);
    // Only the root view.
    assert_eq!(b.matches("View").count(), 1, "{b}");
    assert_eq!(tree(with_ui, true), b);

    // An rsx View lays out the React Native way; flattened, its text is
    // where it was inside the view, plus the view's offset.
    let flat = tree(with_rsx, true);
    let kept = tree(with_rsx, false);
    assert_eq!(flat, "View\n  Text \"a\" [176,4 8x20]\n");
    assert_eq!(
        kept,
        "View\n  View [0,0 360x640]\n    Text \"a\" [176,4 8x20]\n"
    );
}
