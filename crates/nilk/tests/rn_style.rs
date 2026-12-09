//! The React Native style properties beyond the basics: absolute position,
//! flex factors, `align_self`, wrapping, size limits, clipping, per-side
//! borders and corners, shadows and text properties. On the mock backend
//! (360x640 window; text is 8 per character and 20 per line).

use nilk::prelude::*;
use nilk::{Rect, StyleProp};
use nilk_test::TestApp;

fn frame_of_text(app: &TestApp, text: &str) -> Rect {
    app.frame(app.text_node(text))
}

/// The ops and tree a widget gives when mounted.
fn ops(w: impl Into<Widget>) -> (Vec<String>, String) {
    let mut app = TestApp::new(w.into());
    (app.log(), app.tree())
}

#[test]
fn an_absolute_view_is_placed_from_the_parents_padding_box() {
    let app = TestApp::new(
        View::new().children([View::new()
            .style(
                Style::new()
                    .width(200)
                    .height(100)
                    .padding(10)
                    .align_items(AlignItems::Start)
                    .background_color(Colors::WHITE),
            )
            .children([
                Widget::from(Text::new("ab")),
                View::new()
                    .style(Style::new().position(Position::Absolute).top(4).right(6))
                    .children([Text::new("abc")])
                    .into(),
                Text::new("abcd").into(),
            ])]),
    );
    let card = frame_of_text(&app, "ab");
    // Siblings lay out as if the absolute view weren't there.
    let ab = frame_of_text(&app, "ab");
    let abcd = frame_of_text(&app, "abcd");
    assert_eq!(abcd.y - ab.y, 20.0, "{}", app.tree());
    // 4 from the top and 6 from the right of the padding box (200 wide),
    // which starts 10 above and left of the first child.
    let abc = frame_of_text(&app, "abc");
    let padding_box_x = card.x - 10.0;
    let padding_box_y = card.y - 10.0;
    assert_eq!(abc.y, padding_box_y + 4.0, "{}", app.tree());
    assert_eq!(
        abc.x + abc.width,
        padding_box_x + 200.0 - 6.0,
        "{}",
        app.tree()
    );
}

#[test]
fn flex_grow_shares_the_free_space_and_basis_sets_the_start() {
    let app = TestApp::new(
        View::new()
            .style(Style::new().flex_direction(FlexDirection::Row).width(300))
            .children([
                View::new()
                    .style(Style::new().flex_grow(1.0).background_color(Colors::RED))
                    .children([Text::new("a")]),
                View::new()
                    .style(
                        Style::new()
                            .flex_grow(2.0)
                            .flex_basis(30)
                            .background_color(Colors::BLUE),
                    )
                    .children([Text::new("b")]),
            ]),
    );
    let red = app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::RED),
        ))
        .expect("red view");
    let blue = app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::BLUE),
        ))
        .expect("blue view");
    // Starting sizes 8 (the text) and 30; the free 262 shared 1:2.
    let (r, b) = (app.frame(red), app.frame(blue));
    assert!(
        (r.width - (8.0 + 262.0 / 3.0)).abs() < 0.5,
        "{}",
        app.tree()
    );
    assert!(
        (b.width - (30.0 + 2.0 * 262.0 / 3.0)).abs() < 0.5,
        "{}",
        app.tree()
    );
}

#[test]
fn align_self_overrides_the_parents_align_items() {
    let app = TestApp::new(
        View::new()
            .style(Style::new().width(200).align_items(AlignItems::Start))
            .children([
                Widget::from(Text::new("a")),
                View::new()
                    .style(Style::new().align_self(AlignSelf::End))
                    .children([Text::new("bb")])
                    .into(),
            ]),
    );
    let a = frame_of_text(&app, "a");
    let bb = frame_of_text(&app, "bb");
    assert_eq!(a.x + 200.0, bb.x + bb.width, "{}", app.tree());
}

#[test]
fn flex_wrap_makes_a_wrap() {
    let words = || ["aaaa", "bbbb", "cccc"].map(Text::new);
    assert_eq!(
        ops(View::new()
            .style(
                Style::new()
                    .flex_direction(FlexDirection::Row)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(4)
            )
            .children(words())),
        ops(Wrap::new().spacing(4).run_spacing(4).children(words())),
    );
}

#[test]
fn min_and_max_sizes_and_aspect_ratio_hold() {
    let app = TestApp::new(
        View::new()
            .style(Style::new().align_items(AlignItems::Start))
            .children([
                View::new()
                    .style(
                        Style::new()
                            .min_width(100)
                            .max_height(10)
                            .background_color(Colors::RED),
                    )
                    .children([Text::new("a")]),
                View::new()
                    .style(
                        Style::new()
                            .width(120)
                            .aspect_ratio(2.0)
                            .background_color(Colors::BLUE),
                    )
                    .children([Text::new("b")]),
            ]),
    );
    let red = app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::RED),
        ))
        .unwrap();
    let blue = app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::BLUE),
        ))
        .unwrap();
    let (r, b) = (app.frame(red), app.frame(blue));
    assert_eq!((r.width, r.height), (100.0, 10.0), "{}", app.tree());
    assert_eq!((b.width, b.height), (120.0, 60.0), "{}", app.tree());
}

#[test]
fn overflow_hidden_clips_inside_the_decoration() {
    let style = Style::new()
        .overflow(Overflow::Hidden)
        .border_radius(8)
        .shadow_opacity(0.5)
        .background_color(Colors::WHITE);
    let by_hand = Container::new()
        .decoration(
            BoxDecoration::new()
                .color(Colors::WHITE)
                .border_radius(BorderRadius::circular(8))
                .box_shadow([BoxShadow::new()
                    .color(Color::new(0xFF00_0000).with_opacity(0.5))
                    .offset(Offset::new(0, -3))
                    .blur_radius(3)]),
        )
        .child(
            ClipRRect::new()
                .border_radius(BorderRadius::circular(8))
                .child(Column::new().children([Text::new("x")])),
        );
    assert_eq!(
        ops(View::new().style(style).children([Text::new("x")])),
        ops(by_hand)
    );
}

#[test]
fn borders_and_corners_can_be_set_per_side() {
    let style = Style::new()
        .border_width(1)
        .border_color(Colors::GREY)
        .border_bottom_width(3)
        .border_bottom_color(Colors::RED)
        .border_radius(4)
        .border_top_left_radius(12)
        .elevation(4);
    let by_hand = Container::new()
        .decoration(
            BoxDecoration::new()
                .border_radius(BorderRadius {
                    top_left: 12.0,
                    top_right: 4.0,
                    bottom_right: 4.0,
                    bottom_left: 4.0,
                })
                .border(Border {
                    top: BorderSide::new(Colors::GREY, 1),
                    right: BorderSide::new(Colors::GREY, 1),
                    bottom: BorderSide::new(Colors::RED, 3),
                    left: BorderSide::new(Colors::GREY, 1),
                })
                .box_shadow([BoxShadow::new()
                    .color(Color::new(0xFF00_0000).with_opacity(0.24))
                    .offset(Offset::new(0, 2))
                    .blur_radius(4)]),
        )
        .child(Column::new().children([Text::new("x")]));
    assert_eq!(
        ops(View::new().style(style).children([Text::new("x")])),
        ops(by_hand)
    );
}

#[test]
fn text_takes_family_style_spacing_line_height_decoration_and_case() {
    let style = Style::new()
        .font_size(20)
        .font_family("serif")
        .font_style(FontStyle::Italic)
        .letter_spacing(1)
        .line_height(30)
        .text_decoration_line(TextDecoration::Underline)
        .text_transform(TextTransform::Capitalize);
    assert_eq!(
        ops(Text::new("hello big world").style(style)),
        ops(Text::new("Hello Big World").style(
            TextStyle::new()
                .font_size(20)
                .font_family("serif")
                .font_style(FontStyle::Italic)
                .letter_spacing(1)
                .height(1.5)
                .decoration(TextDecoration::Underline)
        )),
    );
    assert_eq!(TextTransform::Uppercase.apply("Ab c"), "AB C");
    assert_eq!(TextTransform::Lowercase.apply("Ab C"), "ab c");
    assert_eq!(TextTransform::Capitalize.apply("a b-c  d"), "A B-c  D");
}

#[test]
fn text_shadow_and_decoration_color_and_style_map_to_the_text_style() {
    let style = Style::new()
        .text_decoration_line(TextDecoration::UnderlineLineThrough)
        .text_decoration_color(Colors::RED)
        .text_decoration_style(TextDecorationStyle::Wavy)
        .text_shadow_offset(Offset::new(1, 2))
        .text_shadow_radius(3);
    assert_eq!(
        ops(Text::new("x").style(style)),
        ops(Text::new("x").style(
            TextStyle::new()
                .decoration(TextDecoration::UnderlineLineThrough)
                .decoration_color(Colors::RED)
                .decoration_style(TextDecorationStyle::Wavy)
                // The color is TextShadow's default.
                .shadow(TextShadow::new().offset(Offset::new(1, 2)).blur_radius(3))
        )),
    );
}

#[test]
fn a_spans_text_style_fields_win_over_the_paragraphs() {
    let base = TextStyle::new()
        .word_spacing(4)
        .shadow(TextShadow::new().color(Colors::BLUE))
        .decoration_color(Colors::GREEN);
    let run = TextStyle::new()
        .shadow(TextShadow::new().color(Colors::RED))
        .decoration_style(TextDecorationStyle::Dotted);
    assert_eq!(
        base.merge(&run),
        TextStyle::new()
            .word_spacing(4)
            .shadow(TextShadow::new().color(Colors::RED))
            .decoration_color(Colors::GREEN)
            .decoration_style(TextDecorationStyle::Dotted)
    );
    assert!(TextDecoration::UnderlineLineThrough.underline());
    assert!(TextDecoration::UnderlineLineThrough.line_through());
    assert!(!TextDecoration::Underline.line_through());
}

StyleSheet! {
    sheet {
        card: {
            position: Position::Absolute,
            top: 8,
            left: 8,
            flex_grow: 1.0,
            align_self: AlignSelf::Center,
            min_width: 40,
            overflow: Overflow::Hidden,
            border_top_left_radius: 6,
            border_left_width: 2,
            border_left_color: Colors::RED,
            shadow_opacity: 0.3,
            shadow_radius: 5,
            shadow_offset: Offset::new(0, 2),
        },
        label: {
            font_family: "monospace",
            line_height: 24,
            text_transform: TextTransform::Uppercase,
        },
    }
}

#[component]
fn SheetRsx() -> Widget {
    rsx! {
        <View>
            <View style={sheet.card}>
                <Text style={sheet.label}>"hi"</Text>
            </View>
        </View>
    }
}

#[component]
fn SheetBuilders() -> Widget {
    View::new()
        .children([View::new()
            .style(sheet.card)
            .children([Text::new("hi").style(sheet.label)])])
        .into()
}

#[test]
fn style_sheets_take_the_new_properties_in_every_syntax() {
    let (rsx, rsx_tree) = ops(rsx! { <SheetRsx /> });
    let (builders, builders_tree) = ops(rsx! { <SheetBuilders /> });
    assert_eq!(rsx, builders);
    assert_eq!(rsx_tree, builders_tree);
    assert!(rsx_tree.contains("\"HI\""), "{rsx_tree}");
}

#[test]
fn transform_and_z_index_are_one_native_view_around_the_rest() {
    let t = ViewTransform::new().translate(4, 6).rotate(15).scale(1.2);
    let style = Style::new()
        .margin(8)
        .background_color(Colors::WHITE)
        .transform(t)
        .z_index(3);
    let by_hand = Padding::new().padding(EdgeInsets::all(8)).child(
        Transform::new().transform(t).z_index(3).child(
            Container::new()
                .decoration(BoxDecoration::new().color(Colors::WHITE))
                .child(Column::new().children([Text::new("x")])),
        ),
    );
    assert_eq!(
        ops(View::new().style(style).children([Text::new("x")])),
        ops(by_hand)
    );
}

#[test]
fn a_transform_leaves_the_layout_alone() {
    let mount = |t: ViewTransform| {
        let app = TestApp::new(
            Column::new().children([
                Widget::from(
                    Transform::new()
                        .transform(t)
                        .child(Container::new().color(Colors::RED).width(40).height(20)),
                ),
                Text::new("below").into(),
            ]),
        );
        let red = app
            .backend
            .find_styled(&StyleProp::Background(Colors::RED))
            .unwrap();
        let red = app.frame(red);
        // Its size and what follows it (its frame's origin is relative to
        // its native parent, which the identity transform flattens away).
        ((red.width, red.height), frame_of_text(&app, "below"))
    };
    assert_eq!(
        mount(ViewTransform::IDENTITY),
        mount(ViewTransform::new().rotate(90).scale(3.0).translate(50, 50))
    );
}

#[test]
fn an_identity_transform_sends_nothing_and_changes_reset_it() {
    #[component]
    fn Spin() -> Widget {
        let mut angle = use_signal(|| 0.0f32);
        Column::new()
            .children(widgets![
                Transform::new()
                    .rotate(angle())
                    .child(Container::new().color(Colors::RED).width(10).height(10)),
                Button::new()
                    .label("spin")
                    .on_pressed(move |_| angle += 45.0),
            ])
            .into()
    }
    let mut app = TestApp::new(rsx! { <Spin /> });
    assert!(!app.log().iter().any(|op| op.contains("transform")));
    app.press_button("spin");
    app.flush();
    assert!(
        app.log()
            .iter()
            .any(|op| op.contains("transform=rotate(45)")),
        "{:?}",
        app.log()
    );
}

#[test]
fn clip_oval_and_clip_path_send_their_shape_in_every_syntax() {
    let path = ShapePath::new()
        .move_to(0.5, 0.0)
        .line_to(1.0, 1.0)
        .line_to(0.0, 1.0)
        .close();
    let log = ops(Column::new().children(widgets![
        ClipOval::new().child(Text::new("a")),
        ClipPath::new().path(path.clone()).child(Text::new("b")),
        ClipPath::new().child(Text::new("c")),
    ]))
    .0;
    let shapes: Vec<&String> = log.iter().filter(|op| op.contains("clip_shape")).collect();
    assert_eq!(shapes.len(), 3, "{log:?}");
    assert!(shapes[0].ends_with("clip_shape=oval"), "{shapes:?}");
    assert!(
        shapes[1].ends_with("clip_shape=path(M0.5,0 L1,1 L0,1 Z)"),
        "{shapes:?}"
    );
    assert!(shapes[2].ends_with("clip_shape=path()"), "{shapes:?}");

    let tri = path.clone();
    assert_eq!(
        ops(rsx! {
            <Column>
                <ClipOval><Text>"a"</Text></ClipOval>
                <ClipPath path={tri}><Text>"b"</Text></ClipPath>
            </Column>
        }),
        ops(Column::new().children(widgets![
            ClipOval::new().child(Text::new("a")),
            ClipPath::new().path(path).child(Text::new("b")),
        ])),
    );
}

#[test]
fn image_tint_and_resize_mode() {
    assert_eq!(BoxFit::from(ResizeMode::Stretch), BoxFit::Fill);
    assert_eq!(BoxFit::from(ResizeMode::Center), BoxFit::ScaleDown);
    assert_eq!(
        ops(Image::asset("a.png").resize_mode(ResizeMode::Cover)),
        ops(Image::asset("a.png").fit(BoxFit::Cover)),
    );
    let log = ops(Image::asset("a.png").tint_color(Colors::RED)).0;
    assert!(
        log.iter()
            .any(|op| op.contains("tint") && op.contains(&format!("{}", Colors::RED.0))),
        "{log:?}"
    );
    assert!(
        !ops(Image::asset("a.png"))
            .0
            .iter()
            .any(|op| op.contains("tint"))
    );
}

#[test]
fn shader_mask_and_color_filtered_send_their_style_and_unset_ones_flatten() {
    let fade = LinearGradient::new([Colors::BLACK, Colors::TRANSPARENT]);
    let log = ops(Column::new().children(widgets![
        ShaderMask::new()
            .gradient(fade.clone())
            .child(Text::new("a")),
        ColorFiltered::new()
            .color_filter(ColorFilter::mode(Colors::BLUE, BlendMode::Modulate))
            .child(Text::new("b")),
    ]))
    .0;
    assert!(log.iter().any(|op| op.contains("shader_mask=")), "{log:?}");
    assert!(
        log.iter()
            .any(|op| op.contains("color_filter=mode(") && op.contains("Modulate")),
        "{log:?}"
    );
    // Without a mask or filter they are plain boxes: flattened away (the
    // same tree; node ids differ).
    assert_eq!(
        ops(Column::new().children(widgets![
            ShaderMask::new().child(Text::new("a")),
            ColorFiltered::new().child(Text::new("b")),
        ]))
        .1,
        ops(Column::new().children(widgets![Text::new("a"), Text::new("b")])).1,
    );
    let g = fade.clone();
    assert_eq!(
        ops(rsx! {
            <ShaderMask gradient={g}><Text>"a"</Text></ShaderMask>
        }),
        ops(ShaderMask::new().gradient(fade).child(Text::new("a"))),
    );
}
