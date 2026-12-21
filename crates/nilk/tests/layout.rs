//! Exact frames from the layout pass, on the mock backend (360x640 window;
//! text is 8 per character and 20 per line).

use nilk::prelude::*;
use nilk::{Rect, Size};
use nilk_test::TestApp;

fn frame_of_text(app: &TestApp, text: &str) -> Rect {
    app.frame(app.text_node(text))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

#[test]
fn column_spacing_and_main_axis_alignment() {
    let app = TestApp::new(
        Column::new()
            .spacing(10)
            .main_axis_alignment(MainAxisAlignment::Center)
            .children([Text::new("ab"), Text::new("abcd")]),
    );
    // 20 + 10 + 20 = 50 tall, centred in 640; each text centred across.
    assert_eq!(frame_of_text(&app, "ab"), rect(172.0, 295.0, 16.0, 20.0));
    assert_eq!(frame_of_text(&app, "abcd"), rect(164.0, 325.0, 32.0, 20.0));
}

#[test]
fn row_space_between_and_cross_end() {
    let app = TestApp::new(
        Row::new()
            .main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .cross_axis_alignment(CrossAxisAlignment::End)
            .children([Text::new("a"), Text::new("bb"), Text::new("ccc")]),
    );
    // The root gives the Row exactly the window: 312 spare, 156 per gap.
    assert_eq!(frame_of_text(&app, "a"), rect(0.0, 620.0, 8.0, 20.0));
    assert_eq!(frame_of_text(&app, "bb"), rect(164.0, 620.0, 16.0, 20.0));
    assert_eq!(frame_of_text(&app, "ccc"), rect(336.0, 620.0, 24.0, 20.0));
}

#[test]
fn cross_axis_stretch_and_rows_inside_columns() {
    let app = TestApp::new(
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .children(widgets![
                Text::new("hi"),
                // A Row takes the Column's full width (MainAxisSize::Max)...
                Row::new().children([Text::new("left")]),
            ]),
    );
    assert_eq!(frame_of_text(&app, "hi"), rect(0.0, 0.0, 360.0, 20.0));
    assert_eq!(frame_of_text(&app, "left"), rect(0.0, 20.0, 32.0, 20.0));
    drop(app);

    // ...unless it is MainAxisSize::Min, then it is centred like any child.
    let app = TestApp::new(
        Column::new().children([Row::new()
            .main_axis_size(MainAxisSize::Min)
            .children([Text::new("mid")])]),
    );
    assert_eq!(frame_of_text(&app, "mid"), rect(168.0, 0.0, 24.0, 20.0));
}

#[test]
fn main_axis_size_inside_an_aligned_container() {
    // Min: the column shrinks to its child and is centred.
    let app = TestApp::new(
        Container::new().alignment(Alignment::CENTER).child(
            Column::new()
                .main_axis_size(MainAxisSize::Min)
                .children([Text::new("abcd")]),
        ),
    );
    assert_eq!(frame_of_text(&app, "abcd"), rect(164.0, 310.0, 32.0, 20.0));
    drop(app);

    // Max: the column takes the whole height, so its child is at the top.
    let app = TestApp::new(
        Container::new()
            .alignment(Alignment::CENTER)
            .child(Column::new().children([Text::new("abcd")])),
    );
    assert_eq!(frame_of_text(&app, "abcd"), rect(164.0, 0.0, 32.0, 20.0));
}

/// The native views below the root, in order, with their frames.
fn views(app: &TestApp) -> Vec<Rect> {
    let mut out = Vec::new();
    for line in app.tree().lines().skip(1) {
        if line.trim_start().starts_with("View") {
            let inner = line.split('[').nth(1).unwrap().trim_end_matches(']');
            let (pos, size) = inner.split_once(' ').unwrap();
            let (x, y) = pos.split_once(',').unwrap();
            let (w, h) = size.split_once('x').unwrap();
            out.push(rect(
                x.parse().unwrap(),
                y.parse().unwrap(),
                w.parse().unwrap(),
                h.parse().unwrap(),
            ));
        }
    }
    out
}

#[test]
fn container_size_padding_margin_and_constraints() {
    // Asserts the views of widgets that paint nothing: they have one only
    // without view flattening (`view_flattening.rs` covers it).
    nilk::debug::set_view_flattening(false);
    let app = TestApp::new(Column::new().children(widgets![
        Container::new().width(100).height(50).color(Colors::BLUE),
        Container::new()
            .padding(EdgeInsets::all(10))
            .child(Text::new("abc")),
        Container::new()
            .margin(EdgeInsets::all(5))
            .child(Text::new("m")),
        Container::new()
            .constraints(BoxConstraints::min(100, 30))
            .child(Text::new("c")),
        Container::new()
            .constraints(BoxConstraints::max(50, f32::INFINITY))
            .child(Text::new("long text here wraps")),
    ]));
    assert_eq!(
        views(&app),
        [
            // Fixed size, centred across the column.
            rect(130.0, 0.0, 100.0, 50.0),
            // Text 24x20 plus 10 padding on each side.
            rect(158.0, 50.0, 44.0, 40.0),
            // 5 margin all round: the margin box is centred.
            rect(176.0, 95.0, 8.0, 20.0),
            // Grown to the minimum.
            rect(130.0, 120.0, 100.0, 30.0),
            // Text wrapped to at most 50 wide: 4 lines, and as wide as its
            // constraint (TextWidthBasis::Parent).
            rect(155.0, 150.0, 50.0, 80.0),
        ]
    );
    // Children are positioned relative to their native parent.
    assert_eq!(frame_of_text(&app, "abc"), rect(10.0, 10.0, 24.0, 20.0));
    assert_eq!(frame_of_text(&app, "m"), rect(0.0, 0.0, 8.0, 20.0));
}

#[test]
fn container_without_child_fills_and_with_alignment_expands() {
    // Asserts the views of widgets that paint nothing: they have one only
    // without view flattening (`view_flattening.rs` covers it).
    nilk::debug::set_view_flattening(false);
    let app = TestApp::new(Container::new().color(Colors::RED));
    assert_eq!(views(&app), [rect(0.0, 0.0, 360.0, 640.0)]);
    drop(app);

    // In a Column, a child-less Container fills the width only (the
    // Column's main axis is unbounded, as in Flutter).
    let app = TestApp::new(Column::new().children([Container::new().color(Colors::RED)]));
    assert_eq!(views(&app), [rect(0.0, 0.0, 360.0, 0.0)]);
    drop(app);

    let app = TestApp::new(
        Container::new()
            .width(200)
            .height(100)
            .alignment(Alignment::BOTTOM_RIGHT)
            .child(Text::new("x")),
    );
    // The root forces its child to the window size (a tight constraint);
    // within it the Container keeps its own size, then aligns its child.
    assert_eq!(views(&app), [rect(0.0, 0.0, 200.0, 100.0)]);
    assert_eq!(frame_of_text(&app, "x"), rect(192.0, 80.0, 8.0, 20.0));
}

#[test]
fn relayout_after_a_text_change_sends_only_changed_frames() {
    let label = Signal::new("a".to_string());
    let mut app = TestApp::with(move || {
        Column::new()
            .children(widgets![Text::new(label()), Text::new("below")])
            .into()
    });
    app.log();
    app.update(|| label.set("abc".into()));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "set_text #3 \"abc\"",
            // Same height, so "below" does not move.
            "frame #3 168,0 24x20",
        ]
    );
    // Wrapping onto two lines (44 + 4 characters) pushes "below" down.
    app.update(|| label.set(["word"; 10].join(" ")));
    assert_eq!(
        app.log()[2..],
        // Wrapped text is as wide as its constraint (TextWidthBasis::Parent).
        ["frame #3 0,0 360x40", "frame #4 160,40 40x20"]
    );
}

#[test]
fn rotation_relays_out() {
    let mut app = TestApp::new(
        Column::new()
            .main_axis_alignment(MainAxisAlignment::Center)
            .children([Text::new("ab")]),
    );
    assert_eq!(frame_of_text(&app, "ab"), rect(172.0, 310.0, 16.0, 20.0));
    app.log();
    app.resize(Size::new(640, 360));
    assert_eq!(app.log(), ["request_flush", "frame #3 312,170 16x20"]);
}

#[test]
fn style_change_sends_only_that_prop() {
    // Asserts the views of widgets that paint nothing: they have one only
    // without view flattening (`view_flattening.rs` covers it).
    nilk::debug::set_view_flattening(false);
    let color = Signal::new(Some(Colors::BLUE));
    let mut app = TestApp::with(move || {
        let mut c = Container::new().width(10).height(10);
        if let Some(color) = color() {
            c = c.color(color);
        }
        c.into()
    });
    app.log();
    app.update(|| color.set(Some(Colors::RED)));
    assert_eq!(
        app.log(),
        ["request_flush", "style #2 background=#FFF44336"]
    );
    app.update(|| color.set(None));
    assert_eq!(
        app.log(),
        ["request_flush", "style #2 background=#00000000"]
    );
}

#[component]
fn LayoutUi(wide: bool) -> Widget {
    ui! {
        Column(
            main_axis_alignment: MainAxisAlignment::SpaceEvenly,
            cross_axis_alignment: CrossAxisAlignment::Start,
            spacing: 4,
            children: [
                Row(main_axis_size: MainAxisSize::Min, spacing: 2.5, children: [
                    Text("a"),
                    Text("b"),
                ]),
                Container(
                    width: if wide { 300 } else { 100 },
                    height: 40,
                    padding: EdgeInsets::symmetric(8, 4),
                    margin: EdgeInsets::only(1, 2, 3, 4),
                    color: Colors::TEAL,
                    alignment: Alignment::CENTER_RIGHT,
                    constraints: BoxConstraints::max(250, 100),
                    child: Text("in"),
                ),
                Container(color: Color::hex("#336699")),
            ],
        )
    }
}

#[component]
fn LayoutBuilders(wide: bool) -> Widget {
    Column::new()
        .main_axis_alignment(MainAxisAlignment::SpaceEvenly)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .spacing(4)
        .children(widgets![
            Row::new()
                .main_axis_size(MainAxisSize::Min)
                .spacing(2.5)
                .children([Text::new("a"), Text::new("b")]),
            Container::new()
                .width(if wide { 300 } else { 100 })
                .height(40)
                .padding(EdgeInsets::symmetric(8, 4))
                .margin(EdgeInsets::only(1, 2, 3, 4))
                .color(Colors::TEAL)
                .alignment(Alignment::CENTER_RIGHT)
                .constraints(BoxConstraints::max(250, 100))
                .child(Text::new("in")),
            Container::new().color(Color::hex("#336699")),
        ])
        .into()
}

#[test]
fn layout_widgets_are_identical_in_both_syntaxes() {
    let run = |root: Widget| {
        let mut app = TestApp::new(root);
        let log = app.log();
        (log, app.tree())
    };
    let (ui_log, ui_tree) = run(LayoutUi::new().wide(true).into());
    let (b_log, b_tree) = run(LayoutBuilders::new().wide(true).into());
    assert_eq!(ui_log, b_log);
    assert_eq!(ui_tree, b_tree);
    // max width 250 wins over width 300.
    assert!(ui_tree.contains("View [1,"), "{ui_tree}");
    assert!(ui_tree.contains(" 250x40]"), "{ui_tree}");
}

const LONG: &str = "a long line of text that wraps over several lines in the row, to see";

fn accent_row() -> Row {
    Row::new()
        .cross_axis_alignment(CrossAxisAlignment::Stretch)
        .children(widgets![
            Container::new().width(4).color(Colors::INDIGO),
            Expanded::new().child(Text::new(LONG)),
        ])
}

#[test]
fn stretch_row_takes_the_whole_height_of_a_bounded_parent() {
    // Without IntrinsicHeight, the Row inside a Center takes all 640.
    let app = TestApp::new(Center::new().child(accent_row()));
    assert_eq!(frame_of_text(&app, LONG), rect(4.0, 0.0, 356.0, 640.0));
}

#[test]
fn intrinsic_height_sizes_a_stretch_row_to_its_tallest_child() {
    let app = TestApp::new(Center::new().child(IntrinsicHeight::new().child(accent_row())));
    // The text wraps to two lines at 356 wide; the bar matches it.
    let text = frame_of_text(&app, LONG);
    assert_eq!(text.width, 356.0);
    assert_eq!(text.height, 40.0);
    let bar = app
        .backend
        .all(nilk::NodeKind::View)
        .into_iter()
        .skip(1) // the root has no frame of its own
        .map(|id| app.frame(id))
        .find(|r| r.width == 4.0)
        .expect("the accent bar is a native view");
    assert_eq!((bar.height, bar.y), (40.0, text.y));
}

#[test]
fn intrinsic_width_sizes_a_stretch_column_to_its_widest_child() {
    let column = || {
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .children(widgets![Text::new("ok"), Text::new("a longer button")])
    };
    // A Column directly in a Column that stretches takes the full width...
    let app = TestApp::new(
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .children(widgets![column()]),
    );
    assert_eq!(frame_of_text(&app, "ok"), rect(0.0, 0.0, 360.0, 20.0));
    drop(app);
    // ...and with IntrinsicWidth only as wide as "a longer button" (15 x 8).
    let app = TestApp::new(
        Column::new()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .children(widgets![IntrinsicWidth::new().child(column())]),
    );
    assert_eq!(frame_of_text(&app, "ok"), rect(0.0, 0.0, 120.0, 20.0));
    assert_eq!(
        frame_of_text(&app, "a longer button"),
        rect(0.0, 20.0, 120.0, 20.0)
    );
}

#[test]
fn intrinsic_widgets_are_identical_in_ui_rsx_and_builders() {
    let tree = |root: Widget| TestApp::new(root).tree();
    let by_hand = tree(
        Center::new()
            .child(IntrinsicHeight::new().child(IntrinsicWidth::new().child(Text::new("hi"))))
            .into(),
    );
    let ui = tree(ui! {
        Center(child: IntrinsicHeight(child: IntrinsicWidth(child: Text("hi"))))
    });
    let rsx = tree(rsx! {
        <Center><IntrinsicHeight><IntrinsicWidth><Text>"hi"</Text></IntrinsicWidth></IntrinsicHeight></Center>
    });
    assert_eq!(ui, by_hand);
    assert_eq!(rsx, by_hand);
}
