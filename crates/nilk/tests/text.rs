//! Text styling, rich text and measurement on the mock backend (360x640
//! window; at 16px a character is 8 wide and a line 20 high, both scaling
//! with the font size).

use nilk::prelude::*;
use nilk::{Rect, TextLayout, TextRun};
use nilk_test::TestApp;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

fn text(app: &TestApp, t: &str) -> Rect {
    app.frame(app.text_node(t))
}

fn bold() -> TextStyle {
    TextStyle::new().font_weight(FontWeight::BOLD)
}

#[test]
fn plain_text_uses_set_text_and_styled_text_set_text_layout() {
    let mut app = TestApp::new(Column::new().children(widgets![
        Text::new("plain"),
        Text::new("big").style(TextStyle::new().font_size(32).color(Colors::RED)),
    ]));
    let log = app.diff_log();
    assert!(
        log.contains(&"set_text #3 \"plain\"".to_string()),
        "{log:#?}"
    );
    assert!(
        log.contains(&"set_text_layout #4 \"big\" | style=[color=#FFF44336 size=32]".to_string()),
        "{log:#?}"
    );
    // Twice the font size: twice as wide and high.
    assert_eq!(text(&app, "big"), rect(156.0, 20.0, 48.0, 40.0));
}

#[test]
fn rich_text_flattens_spans_and_inherits_styles() {
    let red = TextStyle::new().color(Colors::RED);
    let span = TextSpan::new().style(red).children([
        TextSpan::new().text("a "),
        TextSpan::new().text("b").style(bold()),
        // Same style as the previous run: merged into it.
        TextSpan::new().text("c").style(bold()),
        TextSpan::new()
            .style(TextStyle::new().font_size(32))
            .children([TextSpan::new().text("D")]),
    ]);
    let layout = TextLayout::rich(&span);
    let runs: Vec<String> = layout.runs.iter().map(run).collect();
    assert_eq!(
        runs,
        [
            "\"a \" [color=#FFF44336]",
            "\"bc\" [color=#FFF44336 w700]",
            "\"D\" [color=#FFF44336 size=32]",
        ]
    );
    assert_eq!(layout.text(), "a bcD");

    let app = TestApp::new(Center::new().child(Text::rich(span)));
    // 4 characters at 8 plus one at 16; the line height is the paragraph's.
    assert_eq!(text(&app, "a bcD"), rect(156.0, 310.0, 48.0, 20.0));
}

fn run(r: &TextRun) -> String {
    format!("{:?} [{}]", r.text, r.style)
}

#[test]
fn max_lines_ellipsis_soft_wrap_and_width_basis() {
    let long = ["word"; 20].join(" "); // 99 characters: 792 wide
    let app = TestApp::new(Column::new().children(widgets![
        Text::new(long.clone()).key("all"),
        Text::new(format!("{long}.")).max_lines(2).overflow(TextOverflow::Ellipsis),
        Text::new(format!("{long}!")).soft_wrap(false),
        Text::new(format!("{long}?")).text_width_basis(TextWidthBasis::LongestLine),
    ]));
    // Wrapped at 360 (45 characters, 9 words a line): 3 lines, as wide as
    // the column allows (TextWidthBasis::Parent).
    assert_eq!(text(&app, &long), rect(0.0, 0.0, 360.0, 60.0));
    assert_eq!(
        text(&app, &format!("{long}.")),
        rect(0.0, 60.0, 360.0, 40.0)
    );
    // One line, cut at the column's width.
    assert_eq!(
        text(&app, &format!("{long}!")),
        rect(0.0, 100.0, 360.0, 20.0)
    );
    // As wide as the widest line: 9 words, 44 characters.
    assert_eq!(
        text(&app, &format!("{long}?")),
        rect(4.0, 120.0, 352.0, 60.0)
    );
}

#[test]
fn letter_spacing_and_line_height() {
    let app = TestApp::new(Column::new().children(widgets![
        Text::new("abcd").style(TextStyle::new().letter_spacing(2)),
        Text::new("tall").style(TextStyle::new().height(2.0)),
    ]));
    assert_eq!(text(&app, "abcd").width, 40.0);
    // 16px font with height 2: a 32 high line.
    assert_eq!(text(&app, "tall").height, 32.0);
}

#[test]
fn style_changes_send_one_op_and_measure_once() {
    let size = Signal::new(16.0f32);
    let other = Signal::new(0);
    let mut app = TestApp::with(move || {
        Column::new()
            .children(widgets![
                Text::new("styled").style(TextStyle::new().font_size(size())),
                text!("other {other}"),
            ])
            .into()
    });
    app.log();
    app.update(|| size.set(32.0));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "set_text_layout #3 \"styled\" | style=[size=32]",
            "frame #3 132,0 96x40",
            "frame #4 152,40 56x20",
        ]
    );

    // Re-rendering with the same text re-measures nothing, and a changed
    // text is measured once.
    let before = app.backend.text_measures;
    app.update(|| other.set(1));
    assert_eq!(app.backend.text_measures, before + 1);
    app.update(|| size.set(32.0));
    assert_eq!(app.backend.text_measures, before + 1);

    // Going back to plain text replaces the styling.
    drop(app);
    let styled = Signal::new(true);
    let mut app = TestApp::with(move || {
        let t = Text::new("x");
        if styled() { t.style(bold()) } else { t }.into()
    });
    app.log();
    app.update(|| styled.set(false));
    assert_eq!(
        app.diff_log(),
        ["request_flush", "set_text_layout #2 \"x\""]
    );
}

#[component]
fn RichUi(n: i32) -> Widget {
    let b = bold();
    ui! {
        Column(children: [
            Text("n = {n}", style: TextStyle::new().font_size(20), max_lines: 1,
                 overflow: TextOverflow::Ellipsis, text_align: TextAlign::Center,
                 soft_wrap: true, text_width_basis: TextWidthBasis::LongestLine),
            Text::rich(TextSpan(text: "Hello ", children: [
                TextSpan(text: "world", style: b),
                TextSpan(text: " #{n}"),
            ]), max_lines: 2),
            Text::rich("just a span", key: "k"),
        ])
    }
}

#[component]
fn RichBuilders(n: i32) -> Widget {
    Column::new()
        .children(widgets![
            text!("n = {n}")
                .style(TextStyle::new().font_size(20))
                .max_lines(1)
                .overflow(TextOverflow::Ellipsis)
                .text_align(TextAlign::Center)
                .soft_wrap(true)
                .text_width_basis(TextWidthBasis::LongestLine),
            Text::rich(TextSpan::new().text("Hello ").children([
                TextSpan::new().text("world").style(bold()),
                TextSpan::new().text(format!(" #{n}")),
            ]))
            .max_lines(2),
            Text::rich("just a span").key("k"),
        ])
        .into()
}

#[test]
fn text_is_identical_in_both_syntaxes() {
    let run = |root: Widget| {
        let mut app = TestApp::new(root);
        (app.log(), app.tree())
    };
    let (ui_log, ui_tree) = run(RichUi::new().n(7).into());
    let (b_log, b_tree) = run(RichBuilders::new().n(7).into());
    assert_eq!(ui_log, b_log);
    assert_eq!(ui_tree, b_tree);
    assert!(
        ui_log.contains(
            &"set_text_layout #4 \"Hello \" \"world\" [w700] \" #7\" | max_lines=2".to_string()
        ),
        "{ui_log:#?}"
    );
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum OneRoute {
    Only,
}

#[component]
fn Rows() -> Widget {
    Column::new()
        .children((0..20).map(|i| -> Widget {
            Row::new()
                .children(widgets![
                    Text::new(format!("name {i}")),
                    Text::new(format!("{i}.00"))
                ])
                .into()
        }))
        .into()
}

#[component]
fn RowsInNavigator() -> Widget {
    Navigator::new()
        .initial(OneRoute::Only)
        .builder(|_: &OneRoute| -> Widget { Rows::new().into() })
        .into()
}

/// A navigator (a stack its screen fills) or a stack of fixed size doesn't
/// measure the texts below it again for its own size: each text is
/// measured once.
#[test]
fn stacks_of_set_size_measure_each_text_once() {
    let app = TestApp::new(RowsInNavigator::new());
    assert_eq!(app.backend.text_measures, 40);
    drop(app);

    let app = TestApp::new(Stack::new().children(widgets![
        Rows::new(),
        Positioned::new().top(0).child(Text::new("top"))
    ]));
    assert_eq!(app.backend.text_measures, 41);
}
