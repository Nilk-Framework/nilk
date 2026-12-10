//! SingleChildScrollView, ScrollController and ListView on the mock backend.

use nilk::prelude::*;
use nilk::{NodeKind, Rect, Size};
use nilk_test::TestApp;

fn rows(n: usize) -> Vec<Widget> {
    (0..n)
        .map(|i| Text::new(format!("row {i}")).into())
        .collect()
}

/// Ops that create or destroy native views.
fn churn(log: &[String]) -> Vec<&String> {
    log.iter()
        .filter(|op| op.starts_with("create") || op.starts_with("destroy"))
        .collect()
}

// ---------------------------------------------------------------------------
// SingleChildScrollView

#[test]
fn scroll_view_fills_and_sizes_its_content() {
    let mut app = TestApp::new(
        SingleChildScrollView::new()
            .padding(EdgeInsets::all(10))
            .child(Column::new().children(rows(50))),
    );
    let sv = app.scroll_view(0);
    assert_eq!(app.frame(sv), Rect::new(0.0, 0.0, 360.0, 640.0));
    // 50 rows of 20, plus the padding; the column is as wide as the view.
    assert_eq!(app.backend.content_size(sv), Size::new(360, 1020));
    assert_eq!(
        app.frame(app.text_node("row 0")),
        Rect::new(160.0, 10.0, 40.0, 20.0)
    );
    assert_eq!(
        app.frame(app.text_node("row 49")),
        Rect::new(156.0, 990.0, 48.0, 20.0)
    );
    assert!(
        app.log().contains(&"content_size #2 360x1020".to_string()),
        "sent once laid out"
    );
}

#[test]
fn content_size_follows_changes() {
    let n = Signal::new(10);
    let mut app = TestApp::with(move || {
        SingleChildScrollView::new()
            .child(Column::new().children(rows(n())))
            .into()
    });
    let sv = app.scroll_view(0);
    assert_eq!(app.backend.content_size(sv).height, 200.0);
    app.log();
    app.update(|| n.set(40));
    assert_eq!(app.backend.content_size(sv).height, 800.0);
    // Unchanged: not sent again.
    app.log();
    app.update(|| n.set(40));
    assert!(!app.log().iter().any(|op| op.starts_with("content_size")));
}

#[test]
fn horizontal_scroll_view() {
    let app = TestApp::new(Column::new().children(widgets![
            SingleChildScrollView::new()
                .scroll_direction(Axis::Horizontal)
                .child(Row::new().children(rows(10))),
        ]));
    let sv = app.scroll_view(0);
    // Row of 10 texts (6 or 5 characters... "row 0".."row 9" are 5).
    assert_eq!(app.frame(sv), Rect::new(0.0, 0.0, 360.0, 20.0));
    assert_eq!(app.backend.content_size(sv), Size::new(400, 20));
}

#[test]
fn controller_jumps_and_reports() {
    let mut app = TestApp::with(|| {
        let controller = use_scroll_controller();
        Column::new()
            .children(widgets![
                text!("at {}", controller.offset()),
                Button::new().label("down").on_pressed({
                    let c = controller.clone();
                    move |_| c.jump_to(300.0)
                }),
                Button::new().label("far").on_pressed({
                    let c = controller.clone();
                    move |_| c.animate_to(1e6)
                }),
                Expanded::new().child(
                    SingleChildScrollView::new()
                        .controller(controller.clone())
                        .child(Column::new().children(rows(100))),
                ),
            ])
            .into()
    });
    let sv = app.scroll_view(0);
    app.log();
    app.press_button("down");
    let log = app.diff_log();
    assert!(log.contains(&"scroll_to #7 300".to_string()), "{log:#?}");
    assert_eq!(app.backend.scroll_offset(sv), 300.0);
    app.text_node("at 300");

    // Clamped by the platform: the view is 640 - 20 - 80 = 540 high.
    app.press_button("far");
    assert!(
        app.diff_log()
            .contains(&"scroll_to #7 1000000 animated".to_string())
    );
    app.text_node("at 1460");

    // The user scrolls.
    app.scroll(sv, 10.0);
    app.text_node("at 10");
}

// ---------------------------------------------------------------------------
// ListView

fn feed(count: usize) -> ListView {
    ListView::builder()
        .item_count(count)
        .item_builder(|i| Text::new(format!("item {i}")))
}

/// Indices of the items built, in order.
fn built(app: &TestApp) -> Vec<usize> {
    app.backend
        .all(NodeKind::Text)
        .into_iter()
        .filter_map(|id| app.backend.text(id).strip_prefix("item ")?.parse().ok())
        .collect()
}

#[test]
fn list_builds_only_what_is_near_the_viewport() {
    let app = TestApp::new(feed(1000));
    let items = built(&app);
    // 640 visible + 250 below, rows of 20 (measured after a first pass
    // with the 56 estimate).
    assert_eq!(items, (0..45).collect::<Vec<_>>());
    let sv = app.scroll_view(0);
    // Built rows measured; the rest estimated at their average (20).
    assert_eq!(app.backend.content_size(sv).height, 20000.0);
    assert_eq!(app.frame(app.text_node("item 3")).y, 60.0);
}

#[test]
fn first_build_does_not_overbuild_tall_items() {
    // Items of 10 lines (200), far above the 56 estimate.
    let mut app = TestApp::new(
        ListView::builder()
            .item_count(1000)
            .item_builder(|i| Text::new(format!("item {i}{}", "\nline".repeat(9)))),
    );
    // 640 visible + 250 below: items 0 to 4.
    let tall: Vec<_> = app
        .backend
        .all(NodeKind::Text)
        .into_iter()
        .filter(|&id| app.backend.text(id).starts_with("item "))
        .collect();
    assert_eq!(tall.len(), 5);
    // The first item alone sized the estimate: no row was built (with its
    // texts measured) and then dropped.
    let made = app
        .log()
        .iter()
        .filter(|op| op.starts_with("create") && op.contains("Text"))
        .count();
    assert_eq!(made, 5);
}

#[test]
fn scrolling_recycles_rows() {
    let mut app = TestApp::new(feed(1000));
    let sv = app.scroll_view(0);
    app.scroll(sv, 1000.0);
    assert_eq!(built(&app), (37..95).collect::<Vec<_>>());
    let nodes = app.backend.node_count();
    app.log();

    app.scroll(sv, 1200.0);
    assert_eq!(built(&app), (47..105).collect::<Vec<_>>());
    let log = app.log();
    // Ten rows left the top and were reused at the bottom: no native
    // views created or destroyed, only their text changed.
    assert_eq!(churn(&log), Vec::<&String>::new());
    assert_eq!(
        log.iter().filter(|op| op.starts_with("set_text ")).count(),
        10,
        "{log:#?}"
    );
    assert_eq!(app.backend.node_count(), nodes);
    assert_eq!(app.frame(app.text_node("item 100")).y, 2000.0);
}

#[test]
fn far_jumps_keep_memory_flat() {
    let mut app = TestApp::new(feed(1000));
    let sv = app.scroll_view(0);
    app.scroll(sv, 1000.0);
    let nodes = app.backend.node_count();
    for offset in [5000.0, 12000.0, 3000.0, 1e9, 0.0] {
        app.scroll(sv, offset);
        assert!(app.backend.node_count() <= nodes, "at {offset}");
    }
    assert_eq!(built(&app)[0], 0);
}

#[test]
fn measured_extents_replace_estimates() {
    // Odd items are 2 lines (40), even ones 1 (20): 3000 in all.
    let mut app = TestApp::new(ListView::builder().item_count(100).item_builder(|i| {
        Text::new(if i % 2 == 1 {
            format!("item {i}\nmore")
        } else {
            format!("item {i}")
        })
    }));
    let sv = app.scroll_view(0);
    // Scrolling through measures every item.
    let mut at = 0.0;
    while at < app.backend.max_scroll(sv) {
        at += 300.0;
        app.scroll(sv, at);
    }
    assert_eq!(app.backend.content_size(sv).height, 3000.0);
    assert_eq!(app.backend.scroll_offset(sv), 3000.0 - 640.0);
    let last_item = app
        .backend
        .find(|k, t, _| k == NodeKind::Text && t.starts_with("item 99"))
        .unwrap();
    assert_eq!(app.frame(last_item), Rect::new(0.0, 2960.0, 360.0, 40.0));
}

#[test]
fn item_extent_is_exact_without_measuring() {
    let mut app = TestApp::new(feed(1000).item_extent(50));
    let sv = app.scroll_view(0);
    assert_eq!(app.backend.content_size(sv).height, 50000.0);
    app.scroll(sv, 10000.0);
    // From (10000 - 250) / 50 to (10000 + 640 + 250) / 50.
    assert_eq!(built(&app), (195..218).collect::<Vec<_>>());
    // Items are forced to the extent (tight, as in Flutter).
    assert_eq!(
        app.frame(app.text_node("item 200")),
        Rect::new(0.0, 10000.0, 360.0, 50.0)
    );
}

#[test]
fn separated_lists_put_a_separator_between_items() {
    let app = TestApp::new(
        ListView::separated()
            .item_count(3)
            .item_builder(|i| Text::new(format!("item {i}")))
            .separator_builder(|i| Text::new(format!("-{i}-"))),
    );
    let texts: Vec<String> = app
        .backend
        .all(NodeKind::Text)
        .into_iter()
        .map(|id| app.backend.text(id).to_string())
        .collect();
    assert_eq!(texts, ["item 0", "-0-", "item 1", "-1-", "item 2"]);
    assert_eq!(app.frame(app.text_node("item 1")).y, 40.0);
    assert_eq!(app.backend.content_size(app.scroll_view(0)).height, 100.0);
}

#[test]
fn on_end_reached_loads_more() {
    let count = Signal::new(100);
    let calls = Signal::new(0);
    let mut app = TestApp::with(move || {
        feed(count())
            .on_end_reached(move |_| {
                calls.set(calls.peek() + 1);
                count.set(count.peek() + 100);
            })
            .into()
    });
    let sv = app.scroll_view(0);
    assert_eq!(calls.get(), 0);
    // 2000 of content, 640 view, threshold 300: fires past 1060.
    app.scroll(sv, 1000.0);
    assert_eq!(calls.get(), 0);
    app.scroll(sv, 1100.0);
    assert_eq!(calls.get(), 1);
    assert_eq!(count.get(), 200);
    // Further scrolling within the old end doesn't fire again.
    app.scroll(sv, 1300.0);
    assert_eq!(calls.get(), 1);
    // Near the new end (4000) it does, once.
    let mut at = 1300.0;
    while at < 3200.0 {
        at += 300.0;
        app.scroll(sv, at);
    }
    assert_eq!(calls.get(), 2);
    assert_eq!(count.get(), 300);
}

#[test]
fn short_lists_fire_on_end_reached_when_laid_out() {
    let calls = Signal::new(0);
    let _app = TestApp::new(feed(5).on_end_reached(move |_| calls.set(calls.peek() + 1)));
    assert_eq!(calls.get(), 1);
}

#[test]
fn list_view_children_and_padding() {
    let app = TestApp::new(
        ListView::new()
            .padding(EdgeInsets::symmetric(16, 8))
            .children(widgets![Text::new("a"), Text::new("b")]),
    );
    // Items are as wide as the list (less the padding).
    assert_eq!(
        app.frame(app.text_node("a")),
        Rect::new(16.0, 8.0, 328.0, 20.0)
    );
    assert_eq!(app.frame(app.text_node("b")).y, 28.0);
    assert_eq!(app.backend.content_size(app.scroll_view(0)).height, 56.0);
}

// ---------------------------------------------------------------------------
// Both syntaxes

#[component]
fn ScrollUi(n: usize) -> Widget {
    let controller = use_scroll_controller();
    ui! {
        Column(children: [
            SizedBox(height: 100, child: SingleChildScrollView(
                scroll_direction: Axis::Horizontal,
                padding: EdgeInsets::all(4),
                child: Row(children: [Text("a"), Text("b")]),
            )),
            Expanded(child: ListView::separated(
                item_count: n,
                item_builder: |i| Text("item {i}"),
                separator_builder: |_| SizedBox(height: 1),
                controller: controller.clone(),
                cache_extent: 100,
                on_end_reached: |_| {},
                key: "list",
            )),
        ])
    }
}

#[component]
fn ScrollBuilders(n: usize) -> Widget {
    let controller = use_scroll_controller();
    Column::new()
        .children(widgets![
            SizedBox::new().height(100).child(
                SingleChildScrollView::new()
                    .scroll_direction(Axis::Horizontal)
                    .padding(EdgeInsets::all(4))
                    .child(Row::new().children(widgets![Text::new("a"), Text::new("b")])),
            ),
            Expanded::new().child(
                ListView::separated()
                    .item_count(n)
                    .item_builder(|i| text!("item {i}"))
                    .separator_builder(|_| SizedBox::new().height(1))
                    .controller(controller.clone())
                    .cache_extent(100)
                    .on_end_reached(|_| {})
                    .key("list"),
            ),
        ])
        .into()
}

#[test]
fn scrolling_widgets_are_identical_in_both_syntaxes() {
    let run = |root: Widget| {
        let mut app = TestApp::new(root);
        let mut log = app.log();
        app.scroll(app.scroll_view(1), 700.0);
        log.extend(app.log());
        (log, app.tree())
    };
    let (ui_log, ui_tree) = run(ScrollUi::new().n(500usize).into());
    let (b_log, b_tree) = run(ScrollBuilders::new().n(500usize).into());
    assert_eq!(ui_log, b_log);
    assert_eq!(ui_tree, b_tree);
    assert!(ui_tree.contains("Text \"item 40\""), "{ui_tree}");
}

#[test]
fn small_scrolls_do_not_render() {
    let mut app = TestApp::new(feed(1000));
    let sv = app.scroll_view(0);
    app.log();
    // Within half the cache extent of the built rows: nothing to do.
    for offset in [10.0, 50.0, 100.0] {
        app.scroll(sv, offset);
    }
    assert_eq!(app.log(), Vec::<String>::new());
    // Further: rows are recycled.
    app.scroll(sv, 400.0);
    assert!(!app.log().is_empty());
    assert_eq!(built(&app)[0], 7);
}

#[test]
fn layout_listeners_stay_in_the_core() {
    let mut app = TestApp::new(feed(100));
    let log = app.log();
    assert!(log.iter().any(|op| op == "listen #2 Scroll on"), "{log:#?}");
    assert!(!log.iter().any(|op| op.contains("Layout")), "{log:#?}");
}
