//! The React Native style properties beyond the basics: absolute position,
//! flex factors, `align_self`, wrapping, size limits, clipping, per-side
//! borders and corners, shadows and text properties. On the mock backend
//! (360x640 window; text is 8 per character and 20 per line).

use nilk::prelude::*;
use nilk::{Rect, Sides, StyleProp};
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
            background_gradient: StyleGradient::new([Colors::RED, Colors::BLUE]),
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

#[test]
fn sides_merge_respects_shorthand_overrides_and_is_associative() {
    let base = Sides {
        all: Some(16.0),
        ..Sides::default()
    };
    let top_only = Sides {
        top: Some(4.0),
        ..Sides::default()
    };
    assert_eq!(
        base.merge(top_only).insets(),
        EdgeInsets::only(16, 4, 16, 16)
    );

    // Later shorthand overrides earlier more-specific sides.
    let top20 = Sides {
        top: Some(20.0),
        ..Sides::default()
    };
    let all8 = Sides {
        all: Some(8.0),
        ..Sides::default()
    };
    assert_eq!(top20.merge(all8).insets(), EdgeInsets::all(8));

    // Later shorthand keeps its own more-specific side overrides.
    let all8_top2 = Sides {
        all: Some(8.0),
        top: Some(2.0),
        ..Sides::default()
    };
    assert_eq!(
        top20.merge(all8_top2).insets(),
        EdgeInsets::only(8, 2, 8, 8)
    );

    // Axis shorthand clears only its own axis from `self`.
    let top20_left10 = Sides {
        left: Some(10.0),
        top: Some(20.0),
        ..Sides::default()
    };
    let vert4 = Sides {
        vertical: Some(4.0),
        ..Sides::default()
    };
    assert_eq!(
        top20_left10.merge(vert4).insets(),
        EdgeInsets::only(10, 4, 0, 4)
    );
    let horiz6 = Sides {
        horizontal: Some(6.0),
        ..Sides::default()
    };
    assert_eq!(
        base.merge(top20).merge(horiz6).insets(),
        EdgeInsets::only(6, 20, 6, 16)
    );

    // Associativity across shorthand / axis / side combinations.
    let cases = [
        (base, top20, vert4),
        (top20_left10, all8, horiz6),
        (base, top_only, all8),
        (all8, top_only, vert4),
    ];
    for (a, b, c) in cases {
        assert_eq!(
            a.merge(b).merge(c).insets(),
            a.merge(b.merge(c)).insets(),
            "{a:?} / {b:?} / {c:?}"
        );
    }
}

#[test]
fn style_merge_overrides_fields_and_border_shorthands() {
    let base = Style::new()
        .gap(8)
        .padding(16)
        .background_color(Colors::WHITE)
        .border_top_left_radius(12)
        .border_top_width(3)
        .border_top_color(Colors::RED)
        .font_size(18)
        .color(Colors::BLACK);
    let override_s = Style::new()
        .padding_top(4)
        .background_color(Colors::BLUE)
        .border_radius(6)
        .border_width(1)
        .border_color(Colors::GREEN)
        .color(Colors::WHITE);

    let merged = base.merge(override_s);
    assert_eq!(merged.gap, Some(8.0));
    assert_eq!(merged.padding.insets(), EdgeInsets::only(16, 4, 16, 16));
    assert_eq!(merged.background_color, Some(Colors::BLUE));
    assert_eq!(merged.border_radius, Some(6.0));
    assert_eq!(merged.border_top_left_radius, None);
    assert_eq!(merged.border_width, Some(1.0));
    assert_eq!(merged.border_top_width, None);
    assert_eq!(merged.border_color, Some(Colors::GREEN));
    assert_eq!(merged.border_top_color, None);
    assert_eq!(merged.font_size, Some(18.0));
    assert_eq!(merged.color, Some(Colors::WHITE));

    // A later specific corner/side keeps the earlier shorthand on other sides.
    let corner_override = Style::new()
        .border_radius(8)
        .merge(Style::new().border_top_left_radius(0));
    assert_eq!(
        ops(View::new()
            .style(corner_override)
            .children([Text::new("x")])),
        ops(View::new()
            .style(Style::new().border_radius(8).border_top_left_radius(0))
            .children([Text::new("x")])),
    );
}

#[test]
fn view_style_accepts_arrays_slices_vecs_options_and_tuples_in_all_syntaxes() {
    StyleSheet! {
        sheet {
            card: { padding: 12, gap: 6, background_color: Colors::WHITE, border_radius: 8 },
            active: { padding_top: 4, background_color: Colors::INDIGO, opacity: 0.9 },
            unused: { background_color: Colors::RED },
        }
    }

    let expected = ops(View::new()
        .style(
            Style::new()
                .padding(12)
                .padding_top(4)
                .gap(6)
                .background_color(Colors::INDIGO)
                .border_radius(8)
                .opacity(0.9),
        )
        .children([Text::new("ok")]));

    // Builder: merge, array, slice, Vec, Option array, tuple, FromIterator.
    assert_eq!(
        ops(View::new()
            .style(sheet.card.merge(sheet.active))
            .children([Text::new("ok")])),
        expected,
    );
    assert_eq!(
        ops(View::new()
            .style([sheet.card, sheet.active])
            .children([Text::new("ok")])),
        expected,
    );
    let list = vec![sheet.card, sheet.active];
    assert_eq!(
        ops(View::new()
            .style(list.as_slice())
            .children([Text::new("ok")])),
        expected,
    );
    assert_eq!(
        ops(View::new().style(list).children([Text::new("ok")])),
        expected,
    );
    let is_active = true;
    let is_error = false;
    assert_eq!(
        ops(View::new()
            .style([
                Some(sheet.card),
                is_active.then_some(sheet.active),
                is_error.then_some(sheet.unused),
            ])
            .children([Text::new("ok")])),
        expected,
    );
    assert_eq!(
        ops(View::new()
            .style((
                sheet.card,
                is_active.then_some(sheet.active),
                is_error.then_some(sheet.unused),
            ))
            .children([Text::new("ok")])),
        expected,
    );
    let collected: Style = [
        Some(sheet.card),
        is_active.then_some(sheet.active),
        is_error.then_some(sheet.unused),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        ops(View::new().style(collected).children([Text::new("ok")])),
        expected,
    );

    // ui! and rsx! emit identical ops.
    assert_eq!(
        ops(ui! {
            View(
                style: [Some(sheet.card), is_active.then_some(sheet.active)],
                children: [Text("ok")],
            )
        }),
        expected,
    );
    assert_eq!(
        ops(rsx! {
            <View style={[sheet.card, sheet.active]}>
                <Text>"ok"</Text>
            </View>
        }),
        expected,
    );
    assert_eq!(
        ops(rsx! {
            <View style={(sheet.card, is_active.then_some(sheet.active), is_error.then_some(sheet.unused))}>
                <Text>"ok"</Text>
            </View>
        }),
        expected,
    );

    // Option::None leaves the view unstyled.
    let none: Option<Style> = None;
    assert_eq!(
        ops(View::new().style(none).children([Text::new("ok")])),
        ops(View::new().children([Text::new("ok")])),
    );
}

#[test]
fn text_and_text_input_style_merge_arrays_options_and_edge_cases() {
    StyleSheet! {
        sheet {
            base: {
                font_size: 18,
                color: Colors::BLACK,
                line_height: 28,
                text_transform: TextTransform::Uppercase,
            },
            override_s: {
                font_size: 20,
                color: Colors::BLUE,
                font_weight: FontWeight::BOLD,
                text_transform: TextTransform::None,
            },
            capitalize: {
                text_transform: TextTransform::Capitalize,
            },
        }
    }

    // Merging resolves `line_height` against the final `font_size` (28 / 20 = 1.4)
    // and applies only the final `text_transform` (None keeps original casing).
    let expected = ops(Text::new("hello world").style(
        TextStyle::new()
            .font_size(20)
            .color(Colors::BLUE)
            .font_weight(FontWeight::BOLD)
            .height(28.0 / 20.0),
    ));
    assert_eq!(
        ops(Text::new("hello world").style([sheet.base, sheet.override_s])),
        expected,
    );
    assert_eq!(
        ops(ui! { Text("hello world", style: [sheet.base, sheet.override_s]) }),
        expected,
    );
    assert_eq!(
        ops(rsx! { <Text style={[sheet.base, sheet.override_s]}>"hello world"</Text> }),
        expected,
    );
    let done = true;
    assert_eq!(
        ops(rsx! {
            <Text style={(sheet.base, done.then_some(sheet.override_s))}>"hello world"</Text>
        }),
        expected,
    );

    // Later `Capitalize` overrides earlier `Uppercase` without uppercasing first.
    {
        let cap_app = TestApp::new(rsx! {
            <Text style={[sheet.base, sheet.capitalize]}>"hello world"</Text>
        });
        assert!(
            cap_app.tree().contains("\"Hello World\""),
            "{}",
            cap_app.tree()
        );
    }

    // Arrays of `TextStyle` and mixed `(Style, TextStyle)` tuples work too.
    assert_eq!(
        ops(Text::new("hi").style([
            TextStyle::new().font_size(20),
            TextStyle::new().color(Colors::RED),
        ])),
        ops(Text::new("hi").style(TextStyle::new().font_size(20).color(Colors::RED))),
    );
    assert_eq!(
        ops(Text::new("hi").style((
            Style::new().font_size(20).color(Colors::BLACK),
            TextStyle::new().color(Colors::RED),
        ))),
        ops(Text::new("hi").style(TextStyle::new().font_size(20).color(Colors::RED))),
    );

    // `TextInput` and `TextField` share `TextStyleSource`.
    assert_eq!(
        ops(rsx! {
            <TextInput
                value="abc"
                style={[sheet.base, sheet.override_s]}
            />
        }),
        ops(TextField::new().value("abc").style(
            TextStyle::new()
                .font_size(20)
                .color(Colors::BLUE)
                .font_weight(FontWeight::BOLD),
        )),
    );
}

#[test]
fn shorthand_merge_follows_css_order_unlike_react_native() {
    // Padding: unlike React Native / Yoga (where paddingLeft: 10 beats a
    // later padding: 20), Nilk follows CSS order so the later shorthand wins.
    let left10 = Style::new().padding_left(10);
    let pad20 = Style::new().padding(20);
    assert_eq!(left10.merge(pad20).padding.insets(), EdgeInsets::all(20));
    assert_eq!(
        pad20.merge(left10).padding.insets(),
        EdgeInsets::only(10, 20, 20, 20)
    );
    assert_eq!(
        ops(View::new()
            .style([left10, pad20])
            .children([Text::new("x")])),
        ops(View::new().style(pad20).children([Text::new("x")])),
    );
    assert_eq!(
        ops(View::new()
            .style([pad20, left10])
            .children([Text::new("x")])),
        ops(View::new()
            .style(Style::new().padding(20).padding_left(10))
            .children([Text::new("x")])),
    );

    // Margin: same CSS order rule.
    let top5 = Style::new().margin_top(5);
    let margin12 = Style::new().margin(12);
    assert_eq!(top5.merge(margin12).margin.insets(), EdgeInsets::all(12));
    assert_eq!(
        margin12.merge(top5).margin.insets(),
        EdgeInsets::only(12, 5, 12, 12)
    );

    // Border radius: later `border_radius` clears an earlier per-corner radius;
    // reversing lets the specific corner win.
    let tl16 = Style::new().border_top_left_radius(16);
    let rad4 = Style::new().border_radius(4);
    assert_eq!(
        ops(View::new().style([tl16, rad4]).children([Text::new("x")])),
        ops(View::new().style(rad4).children([Text::new("x")])),
    );
    assert_eq!(
        ops(View::new().style([rad4, tl16]).children([Text::new("x")])),
        ops(View::new()
            .style(Style::new().border_radius(4).border_top_left_radius(16))
            .children([Text::new("x")])),
    );

    // Border width and color: later shorthand overrides earlier per-side
    // values; reversing keeps the per-side override.
    let left_bw = Style::new()
        .border_left_width(6)
        .border_left_color(Colors::RED);
    let uniform_b = Style::new().border_width(2).border_color(Colors::BLUE);
    assert_eq!(
        ops(View::new()
            .style([left_bw, uniform_b])
            .children([Text::new("x")])),
        ops(View::new().style(uniform_b).children([Text::new("x")])),
    );
    assert_eq!(
        ops(View::new()
            .style([uniform_b, left_bw])
            .children([Text::new("x")])),
        ops(View::new()
            .style(
                Style::new()
                    .border_width(2)
                    .border_color(Colors::BLUE)
                    .border_left_width(6)
                    .border_left_color(Colors::RED),
            )
            .children([Text::new("x")])),
    );
}

#[test]
fn chained_style_calls_combine_on_text_and_fields() {
    // Calling `.style()` twice on `Text` merges instead of replacing: fields
    // set by the first call stay wherever the second leaves them unset.
    assert_eq!(
        ops(Text::new("hi")
            .style(TextStyle::new().font_size(20).color(Colors::BLUE))
            .style(
                TextStyle::new()
                    .color(Colors::RED)
                    .font_weight(FontWeight::BOLD)
            )),
        ops(Text::new("hi").style(
            TextStyle::new()
                .font_size(20)
                .color(Colors::RED)
                .font_weight(FontWeight::BOLD)
        )),
    );
    // `line_height` in a second `.style()` resolves against the earlier `font_size`.
    assert_eq!(
        ops(Text::new("hi")
            .style(TextStyle::new().font_size(20))
            .style(Style::new().line_height(30).color(Colors::GREEN))),
        ops(Text::new("hi").style(
            TextStyle::new()
                .font_size(20)
                .height(1.5)
                .color(Colors::GREEN)
        )),
    );

    // `TextField` and `TextInput` combine chained `.style()` calls the same way.
    assert_eq!(
        ops(TextField::new()
            .value("abc")
            .style(TextStyle::new().font_size(18).color(Colors::BLACK))
            .style(
                TextStyle::new()
                    .color(Colors::BLUE)
                    .font_weight(FontWeight::BOLD)
            )),
        ops(TextField::new().value("abc").style(
            TextStyle::new()
                .font_size(18)
                .color(Colors::BLUE)
                .font_weight(FontWeight::BOLD)
        )),
    );
    let (mut chained_ops, chained_tree) = ops(TextInput::new()
        .value("abc")
        .style(Style::new().font_size(18).letter_spacing(1))
        .style(Style::new().color(Colors::RED)));
    let (mut combined_ops, combined_tree) = ops(TextInput::new().value("abc").style(
        Style::new()
            .font_size(18)
            .letter_spacing(1)
            .color(Colors::RED),
    ));
    chained_ops.sort();
    combined_ops.sort();
    assert_eq!(chained_ops, combined_ops);
    assert_eq!(chained_tree, combined_tree);
}

#[test]
fn percentage_sizing_works_for_size_limits_insets_and_flex_basis() {
    // width & height as percentages of a 200x100 parent (builder, ui!, rsx!).
    let builder_app = TestApp::new(
        Container::new()
            .width(200)
            .height(100)
            .alignment(Alignment::TOP_LEFT)
            .child(
                Container::new()
                    .width(pct(50))
                    .height(pct(25))
                    .color(Colors::RED)
                    .child(Text::new("a")),
            ),
    );
    let red = builder_app
        .backend
        .find_styled(&StyleProp::Background(Colors::RED))
        .expect("red box");
    assert_eq!(
        builder_app.frame(red),
        Rect::new(0.0, 0.0, 100.0, 25.0),
        "{}",
        builder_app.tree()
    );
    drop(builder_app);

    StyleSheet! {
        sheet {
            parent: { width: 200, height: 100, align_items: AlignItems::Start },
            half: { width: pct(50), height: pct(25), background_color: Colors::BLUE },
        }
    }
    let rsx_app = TestApp::new(rsx! {
        <View style={sheet.parent}>
            <View style={sheet.half}><Text>"a"</Text></View>
        </View>
    });
    let blue = rsx_app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::BLUE),
        ))
        .expect("blue view");
    assert_eq!(
        rsx_app.frame(blue),
        Rect::new(0.0, 0.0, 100.0, 25.0),
        "{}",
        rsx_app.tree()
    );
    drop(rsx_app);

    let ui_app = TestApp::new(ui! {
        Container(
            width: 200,
            height: 100,
            alignment: Alignment::TOP_LEFT,
            child: SizedBox(width: Dimension::percent(50), height: pct(25), child: Text("a")),
        )
    });
    assert_eq!(
        frame_of_text(&ui_app, "a"),
        Rect::new(0.0, 0.0, 100.0, 25.0),
        "{}",
        ui_app.tree()
    );
    drop(ui_app);

    // min_width / max_width percentages.
    let limits_app = TestApp::new(
        View::new()
            .style(Style::new().width(200).align_items(AlignItems::Start))
            .children([
                View::new()
                    .style(
                        Style::new()
                            .min_width(pct(50))
                            .background_color(Colors::RED),
                    )
                    .children([Text::new("a")]),
                View::new()
                    .style(
                        Style::new()
                            .max_width(pct(50))
                            .width(180)
                            .background_color(Colors::BLUE),
                    )
                    .children([Text::new("b")]),
            ]),
    );
    let min_box = limits_app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::RED),
        ))
        .expect("min box");
    let max_box = limits_app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::BLUE),
        ))
        .expect("max box");
    assert_eq!(
        limits_app.frame(min_box).width,
        100.0,
        "{}",
        limits_app.tree()
    );
    assert_eq!(
        limits_app.frame(max_box).width,
        100.0,
        "{}",
        limits_app.tree()
    );
    drop(limits_app);

    // Percentage insets on Positioned and Position::Absolute.
    let pos_app = TestApp::new(Container::new().width(200).height(100).child(
        Stack::new().children(widgets![
                Positioned::new()
                    .left(pct(10))
                    .top(pct(25))
                    .child(Text::new("p")),
            ]),
    ));
    let p = frame_of_text(&pos_app, "p");
    assert_eq!((p.x, p.y), (20.0, 25.0), "{}", pos_app.tree());
    drop(pos_app);

    // Percentage flex_basis inside a 200-wide Row.
    let basis_app = TestApp::new(
        View::new()
            .style(Style::new().flex_direction(FlexDirection::Row).width(200))
            .children([View::new()
                .style(
                    Style::new()
                        .flex_basis(pct(40))
                        .background_color(Colors::GREEN),
                )
                .children([Text::new("a")])]),
    );
    let green = basis_app
        .backend
        .find_styled(&StyleProp::Decoration(
            BoxDecoration::new().color(Colors::GREEN),
        ))
        .expect("green view");
    assert_eq!(basis_app.frame(green).width, 80.0, "{}", basis_app.tree());
    drop(basis_app);

    // Percentage height inside an unbounded SingleChildScrollView falls back
    // to content height rather than collapsing or producing NaN.
    let scroll_app = TestApp::new(
        SingleChildScrollView::new().child(
            Container::new()
                .height(pct(50))
                .color(Colors::RED)
                .child(Text::new("scroll")),
        ),
    );
    let s = frame_of_text(&scroll_app, "scroll");
    assert!(
        s.height >= 20.0 && s.height.is_finite(),
        "{}",
        scroll_app.tree()
    );
}

#[test]
fn background_gradient_is_a_linear_gradient_on_the_decoration() {
    let app = TestApp::new(
        View::new()
            .style(
                Style::new()
                    .width(100)
                    .height(50)
                    .border_radius(8)
                    .background_gradient(
                        StyleGradient::new([Colors::RED, Colors::GREEN, Colors::BLUE])
                            .end(Alignment::BOTTOM_CENTER)
                            .stops([0.0, 0.25, 1.0]),
                    ),
            )
            .children([Text::new("g")]),
    );
    let expected = BoxDecoration::new()
        .gradient(
            LinearGradient::new([Colors::RED, Colors::GREEN, Colors::BLUE])
                .end(Alignment::BOTTOM_CENTER)
                .stops([0.0, 0.25, 1.0]),
        )
        .border_radius(BorderRadius::circular(8));
    assert!(
        app.backend
            .find_styled(&StyleProp::Decoration(expected))
            .is_some(),
        "{}",
        app.tree()
    );
}

#[test]
fn a_merged_style_keeps_the_gradient_and_the_later_one_wins() {
    let base = Style::new().background_gradient(StyleGradient::new([Colors::RED, Colors::BLUE]));
    let over = StyleGradient::new([Colors::WHITE, Colors::BLACK]);
    assert_eq!(
        base.merge(Style::new().gap(4)).background_gradient,
        base.background_gradient
    );
    assert_eq!(
        base.merge(Style::new().background_gradient(over))
            .background_gradient,
        Some(over)
    );
}
