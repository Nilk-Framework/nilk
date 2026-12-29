//! `LayoutBuilder`: its builder gets the space the parent gives it.

use std::cell::RefCell;

use nilk::prelude::*;
use nilk::{NodeKind, Size};
use nilk_test::TestApp;

thread_local! {
    /// The constraints of every build.
    static BUILDS: RefCell<Vec<BoxConstraints>> = const { RefCell::new(Vec::new()) };
}

fn builds() -> Vec<BoxConstraints> {
    BUILDS.take()
}

/// Records its constraints around `child`.
fn probe(child: impl Fn() -> Widget + 'static) -> LayoutBuilder {
    LayoutBuilder::new().builder(move |c| {
        BUILDS.with_borrow_mut(|b| b.push(c));
        child()
    })
}

fn sized(w: i32, h: i32) -> Widget {
    Container::new()
        .width(w)
        .height(h)
        .color(Colors::RED)
        .into()
}

const INF: f32 = f32::INFINITY;

/// What the builder gets with `wrap` around it, in a 400x800 window.
fn constraints(wrap: impl FnOnce(Widget) -> Widget) -> BoxConstraints {
    let _app = TestApp::with_window(wrap(probe(|| sized(10, 20)).into()), Size::new(400, 800));
    let all = builds();
    assert_eq!(all.len(), 1, "built once: {all:?}");
    all[0]
}

#[test]
fn constraints_come_from_the_parent() {
    let c = constraints(|w| SizedBox::new().width(150).height(90).child(w).into());
    assert_eq!(c, BoxConstraints::tight(Size::new(150, 90)));

    let c = constraints(|w| Center::new().child(w).into());
    assert_eq!(c, BoxConstraints::loose(Size::new(400, 800)));

    let padded = |w| Padding::new().padding(EdgeInsets::all(20)).child(w);
    let c = constraints(|w| Center::new().child(padded(w)).into());
    assert_eq!(c, BoxConstraints::loose(Size::new(360, 760)));

    // No height limit in a column or a scroll view, no width limit in a row.
    let c = constraints(|w| Column::new().children([w]).into());
    assert_eq!((c.max_width, c.max_height), (400.0, INF));
    let c = constraints(|w| SingleChildScrollView::new().child(w).into());
    assert_eq!((c.max_width, c.max_height), (400.0, INF));
    let c = constraints(|w| Row::new().children([w]).into());
    assert_eq!((c.max_width, c.max_height), (INF, 800.0));

    // A share of a row.
    let c = constraints(|w| {
        let left = Expanded::new().flex(3).child(sized(1, 1));
        Row::new()
            .children(widgets![left, Expanded::new().child(w)])
            .into()
    });
    assert_eq!((c.min_width, c.max_width), (100.0, 100.0));
}

#[test]
fn a_child_larger_than_the_box_does_not_change_its_constraints() {
    let big = || probe(|| sized(900, 900));
    for root in [
        Widget::from(Center::new().child(big())),
        Stack::new().children(widgets![big()]).into(),
        Align::new()
            .alignment(Alignment::TOP_LEFT)
            .child(big())
            .into(),
    ] {
        let _app = TestApp::with_window(root, Size::new(400, 800));
        assert_eq!(builds(), [BoxConstraints::loose(Size::new(400, 800))]);
    }
}

#[component]
fn Tally() -> Widget {
    let mut n = use_signal(|| 0);
    ui! { Button(label: "tapped {n}", on_pressed: move |_| n += 1) }
}

/// Two columns when wide, one when narrow; `Tally` is in both.
#[component]
fn Panes() -> Widget {
    ui! {
        LayoutBuilder(builder: |c: BoxConstraints| {
            let name = if c.max_width > 300.0 { "wide" } else { "narrow" };
            ui! { Column(children: [Text("{name} {c.max_width}"), Tally()]) }
        })
    }
}

#[test]
fn a_resize_builds_again_and_keeps_state() {
    let mut app = TestApp::with_window(Panes::new(), Size::new(400, 800));
    app.press_button("tapped 0");
    assert!(app.tree().contains("wide 400"), "{}", app.tree());
    app.resize(Size::new(200, 800));
    assert!(app.tree().contains("narrow 200"), "{}", app.tree());
    assert!(app.tree().contains("tapped 1"), "{}", app.tree());
}

#[test]
fn builds_only_when_something_changed() {
    let mut app = TestApp::with_window(
        Column::new().children(widgets![Tally::new(), probe(|| sized(10, 20))]),
        Size::new(400, 800),
    );
    assert_eq!(builds().len(), 1);
    app.press_button("tapped 0");
    // A height it has no limit on.
    app.resize(Size::new(400, 700));
    assert_eq!(builds(), []);
    app.resize(Size::new(300, 700));
    assert_eq!(builds().len(), 1);
}

/// Without props, so it doesn't render again with its parent.
#[component]
fn Pane() -> Widget {
    probe(|| sized(10, 20)).into()
}

/// Loose or tight, the box is the same size: only the minimum differs.
#[component]
fn Fits() -> Widget {
    let tight = use_signal(|| false);
    let fit = if tight() {
        StackFit::Expand
    } else {
        StackFit::Loose
    };
    let stack = Stack::new().fit(fit).children(widgets![Pane::new()]);
    Column::new()
        .children(widgets![
            Button::new()
                .label("fit")
                .on_pressed(move |_| tight.set(true)),
            SizedBox::new().width(200).height(300).child(stack),
        ])
        .into()
}

#[test]
fn loose_to_tight_is_reported() {
    let mut app = TestApp::with_window(Fits::new(), Size::new(400, 800));
    assert_eq!(builds(), [BoxConstraints::loose(Size::new(200, 300))]);
    app.press_button("fit");
    assert_eq!(
        builds().last(),
        Some(&BoxConstraints::tight(Size::new(200, 300)))
    );
}

#[test]
fn nested_builders() {
    let mut app = TestApp::with_window(
        LayoutBuilder::new().builder(|outer| {
            let half = outer.max_width / 2.0;
            Row::new().children(widgets![
                SizedBox::new()
                    .width(half)
                    .child(LayoutBuilder::new().builder(|c| text!("inner {c.max_width}")))
            ])
        }),
        Size::new(400, 800),
    );
    assert!(app.tree().contains("inner 200"), "{}", app.tree());
    app.resize(Size::new(300, 800));
    assert!(app.tree().contains("inner 150"), "{}", app.tree());
}

/// A hook in the builder itself, and a signal it reads.
#[test]
fn hooks_and_signals_in_the_builder() {
    let mut app = TestApp::with(|| {
        LayoutBuilder::new()
            .builder(|c: BoxConstraints| {
                let mut n = use_signal(|| 0);
                let label = format!("{n} in {}", c.max_width);
                Button::new().label(label).on_pressed(move |_| n += 1)
            })
            .into()
    });
    app.resize(Size::new(400, 800));
    app.press_button("0 in 400");
    app.resize(Size::new(300, 800));
    app.press_button("1 in 300");
    assert!(app.tree().contains("2 in 300"), "{}", app.tree());
}

/// The child arrives in the first update.
#[test]
fn nothing_is_shown_without_the_child() {
    let app = TestApp::with_window(Panes::new(), Size::new(400, 800));
    app.button("tapped 0");
    assert_eq!(app.nth(NodeKind::Text, 0), app.text_node("wide 400"));
}

#[component]
fn InUi() -> Widget {
    ui! {
        LayoutBuilder(builder: |c: BoxConstraints| {
            if c.max_width > 300.0 {
                ui! { Row(spacing: 12, children: [Text("a"), Text("b")]) }
            } else {
                ui! { Column(spacing: 12, children: [Text("a"), Text("b")]) }
            }
        })
    }
}

#[component]
fn InRsx() -> Widget {
    rsx! {
        <LayoutBuilder builder={|c: BoxConstraints| {
            if c.max_width > 300.0 {
                rsx! { <Row spacing={12}><Text>"a"</Text><Text>"b"</Text></Row> }
            } else {
                rsx! { <Column spacing={12}><Text>"a"</Text><Text>"b"</Text></Column> }
            }
        }} />
    }
}

#[component]
fn InBuilders() -> Widget {
    LayoutBuilder::new()
        .builder(|c| -> Widget {
            let ab = widgets![Text::new("a"), Text::new("b")];
            if c.max_width > 300.0 {
                Row::new().spacing(12).children(ab).into()
            } else {
                Column::new().spacing(12).children(ab).into()
            }
        })
        .into()
}

#[test]
fn the_syntaxes_are_equal() {
    let run = |root: Widget| {
        let mut app = TestApp::with_window(root, Size::new(400, 800));
        let wide = app.tree();
        app.resize(Size::new(200, 800));
        (wide, app.tree(), app.log())
    };
    let ui = run(InUi::new().into());
    assert_ne!(ui.0, ui.1);
    assert_eq!(ui, run(InRsx::new().into()));
    assert_eq!(ui, run(InBuilders::new().into()));
}
