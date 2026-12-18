//! Exact frames for the layout widgets on the mock backend (360x640
//! window; text is 8 per character and 20 per line).

use nilk::prelude::*;
use nilk::{EdgeInsets as Insets, Rect, Size, WindowMetrics};
use nilk_test::TestApp;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

fn assert_close(actual: Rect, expected: Rect) {
    let close = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(
        close(actual.x, expected.x)
            && close(actual.y, expected.y)
            && close(actual.width, expected.width)
            && close(actual.height, expected.height),
        "{actual} != {expected}"
    );
}

fn text(app: &TestApp, t: &str) -> Rect {
    app.frame(app.text_node(t))
}

/// The frame of the native view with background `color`.
fn box_of(app: &TestApp, color: Color) -> Rect {
    let id = app
        .backend
        .find_styled(&nilk::StyleProp::Background(color))
        .unwrap_or_else(|| panic!("no view colored {color}\n{}", app.tree()));
    app.frame(id)
}

const A: Color = Colors::RED;
const B: Color = Colors::GREEN;
const C: Color = Colors::BLUE;

fn fill(color: Color) -> Container {
    Container::new().color(color)
}

#[test]
fn expanded_shares_free_space_and_children_fill_the_cross_axis() {
    let app = TestApp::new(Row::new().children(widgets![
        SizedBox::new().width(40).child(fill(A)),
        Expanded::new().child(fill(B)),
        Expanded::new().flex(2).child(fill(C)),
    ]));
    // 320 free: 1/3 and 2/3. The child-less Containers expand, so their
    // boxes take the Row's full (loose) height, as in Flutter.
    assert_close(box_of(&app, A), rect(0.0, 0.0, 40.0, 640.0));
    assert_close(box_of(&app, B), rect(40.0, 0.0, 320.0 / 3.0, 640.0));
    assert_close(
        box_of(&app, C),
        rect(40.0 + 320.0 / 3.0, 0.0, 640.0 / 3.0, 640.0),
    );
}

#[test]
fn spacer_and_flexible() {
    let app =
        TestApp::new(Row::new().children(widgets![Text::new("a"), Spacer::new(), Text::new("b"),]));
    assert_eq!(text(&app, "a"), rect(0.0, 310.0, 8.0, 20.0));
    assert_eq!(text(&app, "b"), rect(352.0, 310.0, 8.0, 20.0));
    drop(app);

    // Flexible (loose): short content keeps its natural size...
    let app = TestApp::new(Row::new().children(widgets![
        Flexible::new().child(Text::new("ab")),
        Container::new().width(100).height(10).color(A),
    ]));
    assert_eq!(text(&app, "ab"), rect(0.0, 310.0, 16.0, 20.0));
    assert_eq!(box_of(&app, A), rect(16.0, 315.0, 100.0, 10.0));
    drop(app);

    // ...long content is limited to the space left, and wraps.
    let long = ["word"; 12].join(" ");
    let app = TestApp::new(Row::new().children(widgets![
        Flexible::new().child(Text::new(long.clone())),
        SizedBox::new().width(100),
    ]));
    assert_eq!(text(&app, &long), rect(0.0, 300.0, 260.0, 40.0));
}

#[test]
fn center_align_and_padding() {
    let app = TestApp::new(Center::new().child(Text::new("abcd")));
    assert_eq!(text(&app, "abcd"), rect(164.0, 310.0, 32.0, 20.0));
    drop(app);

    let app = TestApp::new(
        Align::new()
            .alignment(Alignment::BOTTOM_RIGHT)
            .child(Text::new("ab")),
    );
    assert_eq!(text(&app, "ab"), rect(344.0, 620.0, 16.0, 20.0));
    drop(app);

    let app = TestApp::new(Padding::new().padding(Insets::all(10)).child(fill(A)));
    assert_eq!(box_of(&app, A), rect(10.0, 10.0, 340.0, 620.0));
}

#[test]
fn sized_box() {
    let app = TestApp::new(Column::new().children(widgets![
        SizedBox::new().width(100).height(50).child(fill(A)),
        SizedBox::shrink(),
        Text::new("after"),
    ]));
    // The child is forced to the box's size.
    assert_eq!(box_of(&app, A), rect(130.0, 0.0, 100.0, 50.0));
    assert_eq!(text(&app, "after"), rect(160.0, 50.0, 40.0, 20.0));
    drop(app);

    let app = TestApp::new(Center::new().child(SizedBox::expand().child(fill(B))));
    assert_eq!(box_of(&app, B), rect(0.0, 0.0, 360.0, 640.0));
}

#[test]
fn stack_and_positioned() {
    // The stack is as big as its largest non-positioned child.
    let app = TestApp::new(Center::new().child(Stack::new().children(widgets![
        Container::new().width(200).height(100).color(A),
        Positioned::new().top(10).right(10).child(Text::new("x")),
        Positioned::fill().child(fill(B)),
    ])));
    assert_eq!(box_of(&app, A), rect(80.0, 270.0, 200.0, 100.0));
    assert_eq!(text(&app, "x"), rect(262.0, 280.0, 8.0, 20.0));
    assert_eq!(box_of(&app, B), rect(80.0, 270.0, 200.0, 100.0));
    drop(app);

    // Alignment places the non-positioned children.
    let app = TestApp::new(Center::new().child(
        Stack::new().alignment(Alignment::CENTER).children(widgets![
            Container::new().width(200).height(100).color(A),
            Text::new("ab"),
        ]),
    ));
    assert_eq!(text(&app, "ab"), rect(172.0, 310.0, 16.0, 20.0));
    drop(app);

    // StackFit::Expand: non-positioned children are the stack's size.
    let app = TestApp::new(
        Stack::new()
            .fit(StackFit::Expand)
            .children(widgets![Text::new("full")]),
    );
    assert_eq!(text(&app, "full"), rect(0.0, 0.0, 360.0, 640.0));
}

#[test]
fn wrap_starts_new_runs() {
    let app = TestApp::new(
        Wrap::new()
            .spacing(10)
            .run_spacing(5)
            .children((0..6).map(|i| {
                Container::new()
                    .width(100)
                    .height(20)
                    .color(Color::new(0xFF00_0000 | i))
            })),
    );
    let frames: Vec<Rect> = (0..6)
        .map(|i| box_of(&app, Color::new(0xFF00_0000 | i)))
        .collect();
    assert_eq!(
        frames,
        [
            rect(0.0, 0.0, 100.0, 20.0),
            rect(110.0, 0.0, 100.0, 20.0),
            rect(220.0, 0.0, 100.0, 20.0),
            rect(0.0, 25.0, 100.0, 20.0),
            rect(110.0, 25.0, 100.0, 20.0),
            rect(220.0, 25.0, 100.0, 20.0),
        ]
    );
    drop(app);

    // Centred runs.
    let app = TestApp::new(
        Wrap::new()
            .alignment(WrapAlignment::Center)
            .children([Text::new("ab"), Text::new("cd")]),
    );
    assert_eq!(text(&app, "ab"), rect(164.0, 0.0, 16.0, 20.0));
    assert_eq!(text(&app, "cd"), rect(180.0, 0.0, 16.0, 20.0));
}

#[test]
fn aspect_ratio_takes_the_width_it_is_allowed() {
    let app = TestApp::new(Column::new().children(widgets![
        AspectRatio::new().aspect_ratio(16.0 / 9.0).child(fill(A)),
        Text::new("below"),
    ]));
    assert_close(box_of(&app, A), rect(0.0, 0.0, 360.0, 202.5));
    assert_close(text(&app, "below"), rect(160.0, 202.5, 40.0, 20.0));
}

#[test]
fn opacity_and_clip_are_native_style_props() {
    // Asserts the views of widgets that paint nothing: they have one only
    // without view flattening (`view_flattening.rs` covers it).
    nilk::debug::set_view_flattening(false);
    let faded = Signal::new(0.5f32);
    let mut app = TestApp::with(move || {
        Column::new()
            .children(widgets![
                Opacity::new().opacity(faded()).child(Text::new("faded")),
                ClipRRect::new()
                    .border_radius(BorderRadius::circular(8))
                    .child(Text::new("round")),
            ])
            .into()
    });
    let log = app.log();
    assert!(
        log.contains(&"style #3 opacity=0.5".to_string()),
        "{log:#?}"
    );
    assert!(log.contains(&"style #5 clip=8".to_string()), "{log:#?}");
    // Text is positioned inside its native parent.
    assert_eq!(text(&app, "faded"), rect(0.0, 0.0, 40.0, 20.0));

    app.update(|| faded.set(1.0));
    assert_eq!(app.log(), ["request_flush", "style #3 opacity=1"]);
}

#[test]
fn safe_area_and_use_window_follow_the_window() {
    let mut app = TestApp::with(|| {
        let w = use_window();
        SafeArea::new()
            .child(Column::new().children(widgets![
                Text::new(format!(
                    "{}x{} {:?}",
                    w.size.width,
                    w.size.height,
                    w.orientation()
                )),
                fill(A).height(10),
            ]))
            .into()
    });
    assert!(
        app.tree().contains("Text \"360x640 Portrait\""),
        "{}",
        app.tree()
    );
    assert_eq!(box_of(&app, A), rect(0.0, 20.0, 360.0, 10.0));

    // A notch and a home indicator.
    app.set_window(WindowMetrics {
        size: Size::new(360, 640),
        scale: 3.0,
        safe_area: Insets::only(0, 24, 0, 16),
    });
    assert_eq!(box_of(&app, A), rect(0.0, 44.0, 360.0, 10.0));

    // Rotated: the notch is now on the left.
    app.set_window(WindowMetrics {
        size: Size::new(640, 360),
        scale: 3.0,
        safe_area: Insets::only(24, 0, 0, 12),
    });
    assert!(
        app.tree().contains("Text \"640x360 Landscape\""),
        "{}",
        app.tree()
    );
    assert_eq!(box_of(&app, A), rect(24.0, 20.0, 616.0, 10.0));

    // SafeArea's minimum and disabled sides.
    drop(app);
    let mut app = TestApp::new(
        SafeArea::new()
            .top(false)
            .minimum(Insets::all(8))
            .child(fill(B)),
    );
    app.set_window(WindowMetrics {
        size: Size::new(360, 640),
        scale: 3.0,
        safe_area: Insets::only(0, 24, 0, 16),
    });
    assert_eq!(box_of(&app, B), rect(8.0, 8.0, 344.0, 616.0));
}

#[component]
fn AllUi(n: i32) -> Widget {
    ui! {
        SafeArea(minimum: Insets::all(4), child: Column(children: [
            Padding(padding: Insets::symmetric(8, 2), child: Text("pad {n}")),
            Center(child: Text("center")),
            Align(alignment: Alignment::CENTER_RIGHT, child: Text("right")),
            SizedBox(width: 50, height: 20, child: Text("sized")),
            Row(children: [
                Expanded(flex: 2, child: Text("e")),
                Flexible(fit: FlexFit::Loose, child: Text("f")),
                Spacer(flex: 1),
            ]),
            Stack(alignment: Alignment::CENTER, fit: StackFit::Loose, children: [
                SizedBox(width: 60, height: 30),
                Positioned(left: 1, top: 2, width: 10, height: 10, child: Text("p")),
            ]),
            Wrap(spacing: 4, run_spacing: 2, alignment: WrapAlignment::End,
                 cross_axis_alignment: WrapCrossAlignment::Center,
                 children: [Text("w1"), Text("w2")]),
            AspectRatio(aspect_ratio: 2, child: Opacity(opacity: 0.25, child: Text("o"))),
            ClipRRect(border_radius: BorderRadius::only(1, 2, 3, 4), child: Text("c")),
            FittedBox(fit: BoxFit::Contain, alignment: Alignment::TOP_LEFT, clip: true,
                      child: Text("fitted")),
        ]))
    }
}

#[component]
fn AllBuilders(n: i32) -> Widget {
    SafeArea::new()
        .minimum(Insets::all(4))
        .child(Column::new().children(widgets![
            Padding::new()
                .padding(Insets::symmetric(8, 2))
                .child(text!("pad {n}")),
            Center::new().child(Text::new("center")),
            Align::new()
                .alignment(Alignment::CENTER_RIGHT)
                .child(Text::new("right")),
            SizedBox::new().width(50).height(20).child(Text::new("sized")),
            Row::new().children(widgets![
                Expanded::new().flex(2).child(Text::new("e")),
                Flexible::new().fit(FlexFit::Loose).child(Text::new("f")),
                Spacer::new().flex(1),
            ]),
            Stack::new()
                .alignment(Alignment::CENTER)
                .fit(StackFit::Loose)
                .children(widgets![
                    SizedBox::new().width(60).height(30),
                    Positioned::new()
                        .left(1)
                        .top(2)
                        .width(10)
                        .height(10)
                        .child(Text::new("p")),
                ]),
            Wrap::new()
                .spacing(4)
                .run_spacing(2)
                .alignment(WrapAlignment::End)
                .cross_axis_alignment(WrapCrossAlignment::Center)
                .children([Text::new("w1"), Text::new("w2")]),
            AspectRatio::new()
                .aspect_ratio(2)
                .child(Opacity::new().opacity(0.25).child(Text::new("o"))),
            ClipRRect::new()
                .border_radius(BorderRadius::only(1, 2, 3, 4))
                .child(Text::new("c")),
            FittedBox::new()
                .fit(BoxFit::Contain)
                .alignment(Alignment::TOP_LEFT)
                .clip(true)
                .child(Text::new("fitted")),
        ]))
        .into()
}

#[test]
fn layout_widgets_are_identical_in_both_syntaxes() {
    let run = |root: Widget| {
        let mut app = TestApp::new(root);
        let log = app.log();
        (log, app.tree())
    };
    let (ui_log, ui_tree) = run(AllUi::new().n(3).into());
    let (b_log, b_tree) = run(AllBuilders::new().n(3).into());
    assert_eq!(ui_log, b_log);
    assert_eq!(ui_tree, b_tree);
    assert!(ui_tree.contains("Text \"pad 3\""), "{ui_tree}");
}

/// The transform a `FittedBox` set on its content, and the content's frame.
/// None when it left the content as laid out (no transform is sent then).
fn fitted_opt(app: &TestApp) -> Option<(nilk::ViewTransform, Rect)> {
    let id = app
        .backend
        .find_style_where(|s| matches!(s, nilk::StyleProp::Transform(_)))?;
    let t = app.backend.styles(id).iter().find_map(|s| match s {
        nilk::StyleProp::Transform(t) => Some(*t),
        _ => None,
    })?;
    Some((t, app.frame(id)))
}

fn fitted(app: &TestApp) -> (nilk::ViewTransform, Rect) {
    fitted_opt(app).unwrap_or_else(|| panic!("no transformed view\n{}", app.tree()))
}

#[test]
fn fitted_box_scales_a_wide_child_down_to_its_parent() {
    // 25 characters are 200 wide; the 100 wide box shrinks them to half.
    let app = TestApp::new(
        SizedBox::new().width(100).child(
            FittedBox::new()
                .alignment(Alignment::CENTER_LEFT)
                .child(Text::new("0123456789012345678901234")),
        ),
    );
    let (t, frame) = fitted(&app);
    assert_close(frame, rect(0.0, 0.0, 200.0, 20.0));
    assert!((t.scale_x - 0.5).abs() < 0.001 && (t.scale_y - 0.5).abs() < 0.001);
    // Its scaled left edge stays at the box's left edge.
    assert!((t.translate_x + 50.0).abs() < 0.01, "{t:?}");
}

#[test]
fn fitted_box_in_a_loose_parent_takes_the_window_width_at_most() {
    // 50 characters are 400 wide, 40 more than the 360 wide window.
    let long = "01234567890123456789012345678901234567890123456789";
    let app = TestApp::new(Column::new().children(widgets![
        FittedBox::new().child(Text::new(long)),
        Text::new("below"),
    ]));
    let (t, frame) = fitted(&app);
    assert_close(frame, rect(0.0, 0.0, 400.0, 20.0));
    assert!((t.scale_x - 0.9).abs() < 0.001, "{t:?}");
    // The box is the window's width: the Column's next child is under it,
    // centred as the Column centres its children.
    assert_close(text(&app, "below"), rect(160.0, 20.0, 40.0, 20.0));
}

#[test]
fn fitted_box_leaves_a_child_that_fits_at_its_size() {
    let app =
        TestApp::new(Column::new().children(widgets![FittedBox::new().child(Text::new("fits")),]));
    // Nothing to scale or move: no transform is sent.
    assert!(fitted_opt(&app).is_none(), "{}", app.tree());
}

#[component]
fn Price() -> Widget {
    let digits = use_signal(|| 4usize);
    let price = "9".repeat(digits());
    ui! {
        Column(children: [
            SizedBox(width: 80, child: FittedBox(child: Text(price))),
            Button(label: "more", on_pressed: move |_| digits.set(digits() + 6)),
        ])
    }
}

#[test]
fn fitted_box_rescales_when_its_child_grows() {
    let mut app = TestApp::new(Price::new());
    // 4 digits are 32 wide: not scaled, centred in the 80 wide box.
    let (t, _) = fitted(&app);
    assert!((t.scale_x - 1.0).abs() < 0.001 && (t.translate_x - 24.0).abs() < 0.01);
    app.press_button("more");
    // 10 digits are 80 wide: they fill the box, so the offset is reset.
    assert!(fitted(&app).0.is_identity(), "{}", app.tree());
    app.press_button("more");
    // 16 are 128 wide: scaled to 80/128.
    let (t, frame) = fitted(&app);
    assert_close(frame, rect(140.0, 0.0, 128.0, 20.0));
    assert!((t.scale_x - 0.625).abs() < 0.001, "{t:?}");
}

#[test]
fn fitted_box_without_a_child_is_empty() {
    let app = TestApp::new(FittedBox::new());
    assert!(
        app.backend
            .find_style_where(|s| matches!(s, nilk::StyleProp::Transform(_)))
            .is_none()
    );
}
