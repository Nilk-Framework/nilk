//! Box decoration on the mock backend: style ops, border insets, and both
//! syntaxes.

use nilk::Rect;
use nilk::prelude::*;
use nilk_test::TestApp;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

fn card() -> BoxDecoration {
    BoxDecoration::new()
        .color(Colors::WHITE)
        .border(Border::all(Colors::GREY, 2))
        .border_radius(BorderRadius::circular(8))
        .box_shadow([BoxShadow::new()
            .color(Color::new(0x3300_0000))
            .offset(Offset::new(0, 2))
            .blur_radius(4)])
}

#[test]
fn decoration_is_one_style_op_and_the_border_insets_the_child() {
    let mut app = TestApp::new(
        Center::new().child(
            Container::new()
                .decoration(card())
                .padding(EdgeInsets::all(4))
                .child(Text::new("ab")),
        ),
    );
    let log = app.diff_log();
    assert!(
        log.contains(
            &"style #3 decoration=color #FFFFFFFF; border 2 #FF9E9E9E; radius 8; \
              shadow #33000000 0,2 blur 4 spread 0"
                .to_string()
        ),
        "{log:#?}"
    );
    // 16x20 text + 4 padding + 2 border on each side.
    let container = app
        .backend
        .find_styled(&nilk::StyleProp::Decoration(card()));
    assert_eq!(
        app.frame(container.unwrap()),
        rect(166.0, 304.0, 28.0, 32.0)
    );
    // Relative to the container (its native parent).
    assert_eq!(app.frame(app.text_node("ab")), rect(6.0, 6.0, 16.0, 20.0));
}

#[test]
fn uneven_borders_inset_each_side() {
    let border = Border::new()
        .left(BorderSide::new(Colors::RED, 4))
        .bottom(BorderSide::new(Colors::BLUE, 1));
    let app = TestApp::new(
        Center::new().child(
            DecoratedBox::new()
                .decoration(BoxDecoration::new().border(border))
                .child(Text::new("x")),
        ),
    );
    assert_eq!(app.frame(app.text_node("x")), rect(4.0, 0.0, 8.0, 20.0));
    assert_eq!(
        border.to_string(),
        "0 #FF000000,0 #FF000000,1 #FF2196F3,4 #FFF44336"
    );
}

#[test]
fn switching_and_changing_decorations() {
    let decorated = Signal::new(false);
    let blur = Signal::new(4.0f32);
    let mut app = TestApp::with(move || {
        let c = Container::new().width(50).height(50);
        if decorated() {
            c.decoration(BoxDecoration::new().box_shadow([BoxShadow::new().blur_radius(blur())]))
        } else {
            c.color(Colors::RED)
        }
        .into()
    });
    app.log();

    // The removed color is reset before the decoration is set.
    app.update(|| decorated.set(true));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "style #2 background=#00000000",
            "style #2 decoration=shadow #FF000000 0,0 blur 4 spread 0",
        ]
    );

    // A shadow change: one op, no layout.
    app.update(|| blur.set(8.0));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "style #2 decoration=shadow #FF000000 0,0 blur 8 spread 0"
        ]
    );

    app.update(|| decorated.set(false));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "style #2 decoration=none",
            "style #2 background=#FFF44336",
        ]
    );
}

#[test]
fn gradient_stops() {
    let g = LinearGradient::new([Colors::RED, Colors::GREEN, Colors::BLUE]);
    assert_eq!(g.resolved_stops(), [0.0, 0.5, 1.0]);
    assert_eq!(
        g.clone().stops([0.0, 0.2, 1.0]).resolved_stops(),
        [0.0, 0.2, 1.0]
    );
    // Stops that don't match the colors are ignored.
    assert_eq!(g.clone().stops([0.3]).resolved_stops(), [0.0, 0.5, 1.0]);
    assert!(BoxDecoration::new().is_empty());
    assert!(!BoxDecoration::new().gradient(g).is_empty());
}

/// The color drawn at `pos`: the platforms blend the stops in sRGB.
fn drawn(g: &LinearGradient, pos: f32) -> [f32; 4] {
    let stops = g.resolved_stops();
    let i = stops.iter().rposition(|s| *s <= pos).unwrap();
    let j = (i + 1).min(stops.len() - 1);
    let span = stops[j] - stops[i];
    let t = if span > 0.0 {
        (pos - stops[i]) / span
    } else {
        0.0
    };
    let c = |c: Color| [c.alpha(), c.red(), c.green(), c.blue()].map(f32::from);
    let (a, b) = (c(g.colors[i]), c(g.colors[j]));
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

fn close(got: [f32; 4], want: [u8; 4], by: f32) -> bool {
    got.iter()
        .zip(want)
        .all(|(g, w)| (g - w as f32).abs() <= by)
}

#[test]
fn oklab_gradients() {
    let (black, white) = (Color::new(0xFF000000), Color::new(0xFFFFFFFF));
    let (blue, yellow) = (Color::new(0xFF0000FF), Color::new(0xFFFFFF00));

    // CSS `color-mix(in oklab, ..)` gives the same middles.
    let g = LinearGradient::new([black, white]).oklab();
    assert!(close(drawn(&g, 0.5), [255, 99, 99, 99], 1.0));
    let g = LinearGradient::new([blue, yellow]).oklab();
    assert!(close(drawn(&g, 0.5), [255, 108, 171, 199], 1.0));
    // In sRGB it is grey.
    let srgb = LinearGradient::new([blue, yellow]);
    assert!(close(drawn(&srgb, 0.5), [255, 128, 128, 128], 1.0));

    // The colors stay where they were, and the stops increase.
    let g = LinearGradient::new([blue, yellow, black])
        .stops([0.1, 0.4, 0.9])
        .oklab();
    let stops = g.resolved_stops();
    assert!(stops.is_sorted(), "{stops:?}");
    for (color, stop) in [(blue, 0.1), (yellow, 0.4), (black, 0.9)] {
        let i = stops.iter().position(|s| *s == stop).unwrap();
        assert_eq!(g.colors[i], color);
    }

    // Nothing to blend: a hard edge, equal colors, one color, none.
    for g in [
        LinearGradient::new([blue, yellow]).stops([0.5, 0.5]),
        LinearGradient::new([blue, blue]),
        LinearGradient::new([blue]),
        LinearGradient::new([]),
    ] {
        assert_eq!(g.clone().oklab().colors, g.colors);
    }

    // Fading out doesn't tint towards the transparent end's black.
    let g = LinearGradient::new([yellow, Color::new(0)]).oklab();
    assert!(close(drawn(&g, 0.5), [128, 255, 255, 0], 1.0));

    let radial = RadialGradient::new([black, white]).oklab();
    let sweep = SweepGradient::new([black, white]).oklab();
    assert_eq!(radial.colors, sweep.colors);
    assert_eq!(radial.stops, sweep.stops);
}

#[test]
fn tile_mode_gradients() {
    let (red, blue) = (Colors::RED, Colors::BLUE);
    let g = LinearGradient::new([red, blue]);

    // Clamp is what the platforms already do, and one tile is no tiling.
    for mode in [TileMode::Clamp, TileMode::Repeat, TileMode::Mirror] {
        let times = if matches!(mode, TileMode::Clamp) {
            4
        } else {
            1
        };
        let tiled = g.clone().tile_mode(mode, times);
        assert_eq!(tiled.colors, g.colors);
        assert_eq!(tiled.stops, g.stops);
    }

    // Repeat: the ramp over again in each quarter, with a hard edge between.
    let r = g.clone().tile_mode(TileMode::Repeat, 4);
    assert_eq!(r.colors, [red, blue, red, blue, red, blue, red, blue]);
    assert_eq!(
        r.resolved_stops(),
        [0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0]
    );

    // Mirror: back and forth, so the colors meet where it turns.
    let m = g.clone().tile_mode(TileMode::Mirror, 4);
    assert_eq!(m.colors, [red, blue, red, blue, red]);
    assert_eq!(m.resolved_stops(), [0.0, 0.25, 0.5, 0.75, 1.0]);

    // Stops ride along, and stay sorted inside 0.0-1.0.
    let s = LinearGradient::new([red, blue])
        .stops([0.25, 0.75])
        .tile_mode(TileMode::Repeat, 2);
    assert_eq!(s.colors, [red, blue, red, blue]);
    assert_eq!(s.resolved_stops(), [0.125, 0.375, 0.625, 0.875]);
    for g in [r, m, s] {
        let stops = g.resolved_stops();
        assert!(stops.is_sorted(), "{stops:?}");
        assert!(stops.iter().all(|s| (0.0..=1.0).contains(s)), "{stops:?}");
        assert_eq!(stops.len(), g.colors.len());
    }

    // Nothing to repeat: one color, or none.
    for g in [LinearGradient::new([red]), LinearGradient::new([])] {
        let tiled = g.clone().tile_mode(TileMode::Repeat, 3);
        assert_eq!(tiled.colors, g.colors);
    }

    // The same on all three kinds.
    let radial = RadialGradient::new([red, blue]).tile_mode(TileMode::Mirror, 4);
    let sweep = SweepGradient::new([red, blue]).tile_mode(TileMode::Mirror, 4);
    assert_eq!(radial.colors, sweep.colors);
    assert_eq!(radial.stops, sweep.stops);
    assert_eq!(radial.colors, [red, blue, red, blue, red]);

    // It draws what it says: red at the ends of a mirrored ramp, blue between.
    let tiled = LinearGradient::new([Color::new(0xFFFF0000), Color::new(0xFF0000FF)])
        .tile_mode(TileMode::Mirror, 2);
    assert!(close(drawn(&tiled, 0.0), [255, 255, 0, 0], 1.0));
    assert!(close(drawn(&tiled, 0.5), [255, 0, 0, 255], 1.0));
    assert!(close(drawn(&tiled, 1.0), [255, 255, 0, 0], 1.0));
}

#[component]
fn DecoUi(n: i32) -> Widget {
    let gradient = LinearGradient::new([Colors::BLUE, Colors::PURPLE])
        .begin(Alignment::TOP_LEFT)
        .end(Alignment::BOTTOM_RIGHT)
        .stops([0.0, 1.0]);
    ui! {
        Column(children: [
            Container(
                decoration: BoxDecoration::new()
                    .gradient(gradient)
                    .border(Border::symmetric(BorderSide::new(Colors::RED, 1), BorderSide::NONE))
                    .border_radius(BorderRadius::only(1, 2, 3, 4)),
                child: Text("n = {n}"),
            ),
            DecoratedBox(
                decoration: BoxDecoration::new()
                    .color(Colors::AMBER)
                    .shape(BoxShape::Circle)
                    .box_shadow([BoxShadow::new().spread_radius(2)]),
                child: SizedBox(width: 40, height: 40),
            ),
        ])
    }
}

#[component]
fn DecoBuilders(n: i32) -> Widget {
    let gradient = LinearGradient::new([Colors::BLUE, Colors::PURPLE])
        .begin(Alignment::TOP_LEFT)
        .end(Alignment::BOTTOM_RIGHT)
        .stops([0.0, 1.0]);
    Column::new()
        .children(widgets![
            Container::new()
                .decoration(
                    BoxDecoration::new()
                        .gradient(gradient)
                        .border(Border::symmetric(
                            BorderSide::new(Colors::RED, 1),
                            BorderSide::NONE
                        ))
                        .border_radius(BorderRadius::only(1, 2, 3, 4)),
                )
                .child(text!("n = {n}")),
            DecoratedBox::new()
                .decoration(
                    BoxDecoration::new()
                        .color(Colors::AMBER)
                        .shape(BoxShape::Circle)
                        .box_shadow([BoxShadow::new().spread_radius(2)]),
                )
                .child(SizedBox::new().width(40).height(40)),
        ])
        .into()
}

#[test]
fn decoration_is_identical_in_both_syntaxes() {
    let run = |root: Widget| {
        let mut app = TestApp::new(root);
        (app.log(), app.tree())
    };
    let (ui_log, ui_tree) = run(DecoUi::new().n(2).into());
    let (b_log, b_tree) = run(DecoBuilders::new().n(2).into());
    assert_eq!(ui_log, b_log);
    assert_eq!(ui_tree, b_tree);
    assert!(
        ui_log.iter().any(|op| op.contains(
            "decoration=gradient -1,-1 -> 1,1 [#FF2196F3 #FF9C27B0] stops [0.0, 1.0]; \
             border 0 #FF000000,1 #FFF44336,0 #FF000000,1 #FFF44336; radius 1,2,3,4"
        )),
        "{ui_log:#?}"
    );
}
