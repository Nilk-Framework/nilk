//! Exact backend operations emitted by the core, using the builder API.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nilk_core::{
    Button, Column, Fragment, Signal, Text, Widget, component_fn, on_cleanup, use_effect, use_memo,
    use_signal, widgets,
};
use nilk_test::TestApp;

#[test]
fn first_mount() {
    let mut app = TestApp::with(|| {
        Column::new()
            .children(widgets![
                Text::new("Hello"),
                Button::new().label("Go").on_pressed(|_| {}),
            ])
            .into()
    });
    // The Column (#2) only lays out: it has no native view, so its
    // children go straight into the root view (#1). Native children are
    // attached after everything is created, then frames are sent.
    assert_eq!(
        app.log(),
        [
            "create #1 View",
            "create #3 Text",
            "set_text #3 \"Hello\"",
            "create #4 Button",
            "set_prop #4 label=\"Go\"",
            "listen #4 Press on",
            "insert #1 <- #3 @0",
            "insert #1 <- #4 @1",
            "frame #3 160,0 40x20",
            "frame #4 156,20 48x40",
            "mount_root #1",
        ]
    );
    assert_eq!(
        app.tree(),
        "View\n  Text \"Hello\" [160,0 40x20]\n  Button \"Go\" [156,20 48x40]\n"
    );
}

#[test]
fn text_change_only_touches_the_text() {
    let mut app = TestApp::with(|| {
        let mut count = use_signal(|| 0);
        Column::new()
            .children(widgets![
                Text::new(format!("Count: {count}")),
                Button::new().label("+1").on_pressed(move |_| count += 1),
            ])
            .into()
    });
    app.diff_log();
    let plus = app.button("+1");
    app.press(plus);
    assert_eq!(app.diff_log(), ["request_flush"]);
    app.flush();
    // The button's handler closure was replaced, but no op was needed.
    assert_eq!(app.diff_log(), ["set_text #3 \"Count: 1\""]);
}

#[test]
fn prop_change_and_removal() {
    let label = Signal::new("Save".to_string());
    let disabled = Signal::new(false);
    let mut app = TestApp::with(move || {
        let mut button = Button::new().label(label());
        if disabled() {
            button = button.enabled(false);
        }
        Column::new().children([button]).into()
    });
    app.diff_log();

    app.update(|| label.set("Saving".into()));
    assert_eq!(
        app.diff_log(),
        ["request_flush", "set_prop #3 label=\"Saving\""]
    );

    app.update(|| disabled.set(true));
    assert_eq!(
        app.diff_log(),
        ["request_flush", "set_prop #3 enabled=false"]
    );

    app.update(|| disabled.set(false));
    assert_eq!(
        app.diff_log(),
        ["request_flush", "set_prop #3 enabled=unset"]
    );
}

#[test]
fn conditional_insert_and_remove() {
    let show = Signal::new(false);
    let mut app = TestApp::with(move || {
        Column::new()
            .children(widgets![
                Text::new("a"),
                show().then(|| Text::new("b")),
                Text::new("c"),
            ])
            .into()
    });
    app.diff_log();

    app.update(|| show.set(true));
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "create #5 Text",
            "set_text #5 \"b\"",
            "insert #1 <- #5 @1",
        ]
    );

    app.update(|| show.set(false));
    assert_eq!(
        app.diff_log(),
        ["request_flush", "remove #1 -/- #5", "destroy #5"]
    );
    assert_eq!(app.shape(), "View\n  Text \"a\"\n  Text \"c\"\n");
}

#[test]
fn conditional_replace_changes_kind() {
    let editing = Signal::new(false);
    let mut app = TestApp::with(move || {
        let body: Widget = if editing() {
            Button::new().label("Done").into()
        } else {
            Text::new("Read").into()
        };
        Column::new().children([body]).into()
    });
    app.diff_log();
    app.update(|| editing.set(true));
    // Old views are removed during the diff; new ones are attached when
    // the diff is committed.
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "create #4 Button",
            "set_prop #4 label=\"Done\"",
            "remove #1 -/- #3",
            "destroy #3",
            "insert #1 <- #4 @0",
        ]
    );
}

fn list_app(items: Signal<Vec<u32>>) -> TestApp {
    TestApp::with(move || {
        let rows: Vec<Text> = items()
            .into_iter()
            .map(|i| Text::new(i.to_string()).key(i))
            .collect();
        Column::new()
            .children(widgets![Text::new("header"), rows, Text::new("footer")])
            .into()
    })
}

#[test]
fn keyed_list_insert_remove_reorder() {
    let items = Signal::new(vec![1, 2, 3]);
    let mut app = list_app(items);
    app.diff_log();
    // #3 header, #4 "1", #5 "2", #6 "3", #7 footer

    app.update(|| items.update(|v| v.push(4)));
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "create #8 Text",
            "set_text #8 \"4\"",
            "insert #1 <- #8 @4"
        ]
    );

    app.update(|| items.update(|v| v.insert(0, 0)));
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "create #9 Text",
            "set_text #9 \"0\"",
            "insert #1 <- #9 @1"
        ]
    );

    app.update(|| items.set(vec![0, 1, 3, 4]));
    assert_eq!(
        app.diff_log(),
        ["request_flush", "remove #1 -/- #5", "destroy #5"]
    );

    // Move the last item to the front: one move, nothing re-created.
    app.update(|| items.set(vec![4, 0, 1, 3]));
    assert_eq!(app.diff_log(), ["request_flush", "insert #1 <- #8 @1"]);

    // Reverse four items: the minimum, three moves.
    app.update(|| items.set(vec![3, 1, 0, 4]));
    let log = app.diff_log();
    assert_eq!(log[0], "request_flush");
    assert_eq!(log.len(), 4, "{log:#?}");
    assert!(
        log[1..].iter().all(|op| op.starts_with("insert #1 <- ")),
        "{log:#?}"
    );
    assert_eq!(
        app.shape(),
        "View\n  Text \"header\"\n  Text \"3\"\n  Text \"1\"\n  Text \"0\"\n  Text \"4\"\n  Text \"footer\"\n"
    );

    // Clear the list.
    app.update(|| items.set(vec![]));
    let log = app.diff_log();
    assert_eq!(log.len(), 1 + 4 * 2, "{log:#?}");
    assert_eq!(app.shape(), "View\n  Text \"header\"\n  Text \"footer\"\n");
}

#[test]
fn keyed_list_of_components_moves_without_rerendering() {
    let items = Signal::new(vec![1u32, 2, 3]);
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let mut app = TestApp::with(move || {
        let rows: Vec<Widget> = items()
            .into_iter()
            .map(|i| {
                let r = r.clone();
                component_fn(move || {
                    r.set(r.get() + 1);
                    Fragment::new()
                        .children([Text::new(format!("{i}a")), Text::new(format!("{i}b"))])
                        .into()
                })
                .with_key(i)
            })
            .collect();
        Column::new().children(rows).into()
    });
    app.diff_log();
    let initial = renders.get();
    assert_eq!(initial, 3);

    app.update(|| items.set(vec![3, 1, 2]));
    // Component 3's two native views move before component 1's: two
    // moves (placed right to left), nothing re-created.
    assert_eq!(
        app.diff_log(),
        ["request_flush", "insert #1 <- #8 @0", "insert #1 <- #7 @0"]
    );
    assert_eq!(
        renders.get(),
        initial,
        "moved components must not re-render"
    );
}

#[test]
fn unmount_destroys_children_first_and_runs_cleanups() {
    let show = Signal::new(true);
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let l = log.clone();
    let mut app = TestApp::with(move || {
        let l = l.clone();
        let child = show().then(|| {
            component_fn(move || {
                let l = l.clone();
                use_effect(move || {
                    l.borrow_mut().push("effect".into());
                    let l = l.clone();
                    on_cleanup(move || l.borrow_mut().push("cleanup".into()));
                });
                Column::new().children([Text::new("inner")]).into()
            })
        });
        Column::new().children([child]).into()
    });
    app.diff_log();
    assert_eq!(*log.borrow(), ["effect"]);

    app.update(|| show.set(false));
    // The inner Column (#3) has no native view: its Text (#4) is what is
    // detached from the root view.
    assert_eq!(
        app.diff_log(),
        ["request_flush", "remove #1 -/- #4", "destroy #4"]
    );
    assert_eq!(*log.borrow(), ["effect", "cleanup"]);

    app.dom.unmount(&mut app.backend);
    assert_eq!(app.diff_log(), ["destroy #1"]);
    assert_eq!(app.backend.node_count(), 0);
}

#[test]
fn many_writes_in_one_event_cause_one_flush_and_one_render() {
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let mut app = TestApp::with(move || {
        r.set(r.get() + 1);
        let a = use_signal(|| 0);
        let mut b = use_signal(|| 0);
        let c = use_signal(String::new);
        Column::new()
            .children(widgets![
                Text::new(format!("{a} {b} {c}")),
                Button::new().label("go").on_pressed(move |_| {
                    a.set(1);
                    b += 2;
                    c.update(|s| s.push('x'));
                }),
            ])
            .into()
    });
    app.diff_log();
    assert_eq!(renders.get(), 1);

    let go = app.button("go");
    app.press(go);
    assert_eq!(app.diff_log(), ["request_flush"]);
    assert_eq!(renders.get(), 1, "nothing renders before the flush");
    app.flush();
    assert_eq!(renders.get(), 2);
    assert_eq!(app.diff_log(), ["set_text #3 \"1 2 x\""]);

    // A second event before the flush runs does not request again.
    app.press(go);
    app.press(go);
    assert_eq!(app.diff_log(), ["request_flush"]);
}

#[test]
fn component_that_does_not_read_a_signal_is_not_rerendered() {
    let count = Signal::new(0);
    let parent = Rc::new(Cell::new(0));
    let reader = Rc::new(Cell::new(0));
    let other = Rc::new(Cell::new(0));
    let (p, r, o) = (parent.clone(), reader.clone(), other.clone());
    let mut app = TestApp::with(move || {
        p.set(p.get() + 1);
        let (r, o) = (r.clone(), o.clone());
        Column::new()
            .children([
                component_fn(move || {
                    r.set(r.get() + 1);
                    Text::new(format!("count {count}")).into()
                }),
                component_fn(move || {
                    o.set(o.get() + 1);
                    Text::new("static").into()
                }),
            ])
            .into()
    });
    app.diff_log();
    app.update(|| count.set(5));
    assert_eq!(app.diff_log(), ["request_flush", "set_text #3 \"count 5\""]);
    assert_eq!((parent.get(), reader.get(), other.get()), (1, 2, 1));
}

#[test]
fn memo_stops_propagation_when_value_is_unchanged() {
    let n = Signal::new(2);
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let mut app = TestApp::with(move || {
        r.set(r.get() + 1);
        let even = use_memo(move || n() % 2 == 0);
        Text::new(if even() { "even" } else { "odd" }).into()
    });
    app.diff_log();
    app.update(|| n.set(4));
    assert_eq!(
        app.diff_log(),
        Vec::<String>::new(),
        "memo unchanged: no flush needed"
    );
    assert_eq!(renders.get(), 1);
    app.update(|| n.set(5));
    assert_eq!(app.diff_log(), ["request_flush", "set_text #2 \"odd\""]);
    assert_eq!(renders.get(), 2);
}

#[test]
fn dirty_child_inserts_at_the_right_place() {
    // The child sits between two siblings; when it re-renders on its own
    // and starts producing a node, that node goes in the middle.
    let show = Signal::new(false);
    let mut app = TestApp::with(move || {
        Column::new()
            .children([
                Text::new("a").into(),
                component_fn(move || show().then(|| Text::new("b")).into()),
                Text::new("c").into(),
            ])
            .into()
    });
    app.diff_log();
    app.update(|| show.set(true));
    assert_eq!(
        app.diff_log(),
        [
            "request_flush",
            "create #5 Text",
            "set_text #5 \"b\"",
            "insert #1 <- #5 @1"
        ]
    );
}

#[test]
#[should_panic(expected = "hooks must not be called conditionally")]
fn conditional_hook_panics() {
    let flag = Signal::new(true);
    let mut app = TestApp::with(move || {
        if flag() {
            use_signal(|| 0);
        }
        Widget::Empty
    });
    app.update(|| flag.set(false));
}
