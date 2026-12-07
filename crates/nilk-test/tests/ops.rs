//! Exact backend operations emitted by the core, using the builder API
//! directly (no macros).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nilk_core::elements::{Button, Text, View};
use nilk_core::{Signal, VNode, component, on_cleanup, use_effect, use_memo, use_signal};
use nilk_test::TestApp;

fn text(s: impl Into<String>) -> VNode {
    Text::new().text(s).build()
}

#[test]
fn first_mount() {
    let mut app = TestApp::new(|_| {
        View::new()
            .child(text("Hello"))
            .child(Button::new().label("Go").on_tap(|_| {}).build())
            .build()
    });
    assert_eq!(
        app.log(),
        [
            "create #1 View",
            "create #2 View",
            "create #3 Text",
            "set_text #3 \"Hello\"",
            "insert #2 <- #3 @0",
            "create #4 Button",
            "set_prop #4 label=\"Go\"",
            "listen #4 Tap on",
            "insert #2 <- #4 @1",
            "insert #1 <- #2 @0",
            "mount_root #1",
        ]
    );
    assert_eq!(
        app.tree(),
        "View\n  View\n    Text \"Hello\"\n    Button \"Go\"\n"
    );
}

#[test]
fn text_change_only_touches_the_text() {
    let mut app = TestApp::new(|_| {
        let mut count = use_signal(|| 0);
        View::new()
            .child(text(format!("Count: {count}")))
            .child(
                Button::new()
                    .label("+1")
                    .on_tap(move |_| count += 1)
                    .build(),
            )
            .build()
    });
    app.log();
    let plus = app.button("+1");
    app.tap(plus);
    assert_eq!(app.log(), ["request_flush"]);
    app.flush();
    // The button's handler closure was replaced, but no op was needed.
    assert_eq!(app.log(), ["set_text #3 \"Count: 1\""]);
}

#[test]
fn prop_change_and_removal() {
    let label = Signal::new("Save".to_string());
    let disabled = Signal::new(false);
    let mut app = TestApp::new(move |_| {
        let mut button = Button::new().label(label.get());
        if disabled.get() {
            button = button.enabled(false);
        }
        View::new().child(button.build()).build()
    });
    app.log();

    app.update(|| label.set("Saving".into()));
    assert_eq!(app.log(), ["request_flush", "set_prop #3 label=\"Saving\""]);

    app.update(|| disabled.set(true));
    assert_eq!(app.log(), ["request_flush", "set_prop #3 enabled=false"]);

    app.update(|| disabled.set(false));
    assert_eq!(app.log(), ["request_flush", "set_prop #3 enabled=unset"]);
}

#[test]
fn conditional_insert_and_remove() {
    let show = Signal::new(false);
    let mut app = TestApp::new(move |_| {
        View::new()
            .child(text("a"))
            .child(if show.get() { text("b") } else { VNode::Empty })
            .child(text("c"))
            .build()
    });
    app.log();

    app.update(|| show.set(true));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "create #5 Text",
            "set_text #5 \"b\"",
            "insert #2 <- #5 @1",
        ]
    );

    app.update(|| show.set(false));
    assert_eq!(
        app.log(),
        ["request_flush", "remove #2 -/- #5", "destroy #5"]
    );
    assert_eq!(app.tree(), "View\n  View\n    Text \"a\"\n    Text \"c\"\n");
}

#[test]
fn conditional_replace_changes_kind() {
    let editing = Signal::new(false);
    let mut app = TestApp::new(move |_| {
        View::new()
            .child(if editing.get() {
                Button::new().label("Done").build()
            } else {
                text("Read")
            })
            .build()
    });
    app.log();
    app.update(|| editing.set(true));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "create #4 Button",
            "set_prop #4 label=\"Done\"",
            "insert #2 <- #4 @0",
            "remove #2 -/- #3",
            "destroy #3",
        ]
    );
}

fn list_app(items: Signal<Vec<u32>>) -> TestApp {
    TestApp::new(move |_| {
        View::new()
            .child(text("header"))
            .child(
                items
                    .get()
                    .into_iter()
                    .map(|i| Text::new().key(i).text(i.to_string()).build()),
            )
            .child(text("footer"))
            .build()
    })
}

#[test]
fn keyed_list_insert_remove_reorder() {
    let items = Signal::new(vec![1, 2, 3]);
    let mut app = list_app(items);
    app.log();
    // #3 header, #4 "1", #5 "2", #6 "3", #7 footer

    app.update(|| items.update(|v| v.push(4)));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "create #8 Text",
            "set_text #8 \"4\"",
            "insert #2 <- #8 @4"
        ]
    );

    app.update(|| items.update(|v| v.insert(0, 0)));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "create #9 Text",
            "set_text #9 \"0\"",
            "insert #2 <- #9 @1"
        ]
    );

    app.update(|| items.set(vec![0, 1, 3, 4]));
    assert_eq!(
        app.log(),
        ["request_flush", "remove #2 -/- #5", "destroy #5"]
    );

    // Move the last item to the front: one move, nothing re-created.
    app.update(|| items.set(vec![4, 0, 1, 3]));
    assert_eq!(app.log(), ["request_flush", "insert #2 <- #8 @1"]);

    // Reverse four items: the minimum, three moves.
    app.update(|| items.set(vec![3, 1, 0, 4]));
    let log = app.log();
    assert_eq!(log[0], "request_flush");
    assert_eq!(log.len(), 4, "{log:#?}");
    assert!(
        log[1..].iter().all(|op| op.starts_with("insert #2 <- ")),
        "{log:#?}"
    );
    assert_eq!(
        app.tree(),
        "View\n  View\n    Text \"header\"\n    Text \"3\"\n    Text \"1\"\n    Text \"0\"\n    Text \"4\"\n    Text \"footer\"\n"
    );

    // Clear the list.
    app.update(|| items.set(vec![]));
    let log = app.log();
    assert_eq!(log.len(), 1 + 4 * 2, "{log:#?}");
    assert_eq!(
        app.tree(),
        "View\n  View\n    Text \"header\"\n    Text \"footer\"\n"
    );
}

#[test]
fn keyed_list_of_components_moves_without_rerendering() {
    let items = Signal::new(vec![1u32, 2, 3]);
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let mut app = TestApp::new(move |_| {
        let r = r.clone();
        View::new()
            .child(items.get().into_iter().map(move |i| {
                let r = r.clone();
                component(
                    move |_: ()| {
                        r.set(r.get() + 1);
                        VNode::fragment([text(format!("{i}a")), text(format!("{i}b"))])
                    },
                    (),
                )
                .with_key(i)
            }))
            .build()
    });
    app.log();
    let initial = renders.get();
    assert_eq!(initial, 3);

    app.update(|| items.set(vec![3, 1, 2]));
    // Component 3's two natives move before component 1's.
    assert_eq!(
        app.log(),
        ["request_flush", "insert #2 <- #7 @0", "insert #2 <- #8 @1"]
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
    let mut app = TestApp::new(move |_| {
        let l = l.clone();
        View::new()
            .child(if show.get() {
                component(
                    move |_: ()| {
                        let l = l.clone();
                        use_effect(move || {
                            l.borrow_mut().push("effect".into());
                            let l = l.clone();
                            on_cleanup(move || l.borrow_mut().push("cleanup".into()));
                        });
                        View::new().child(text("inner")).build()
                    },
                    (),
                )
            } else {
                VNode::Empty
            })
            .build()
    });
    app.log();
    assert_eq!(*log.borrow(), ["effect"]);

    app.update(|| show.set(false));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "remove #2 -/- #3",
            "destroy #4",
            "destroy #3"
        ]
    );
    assert_eq!(*log.borrow(), ["effect", "cleanup"]);

    app.dom.unmount(&mut app.backend);
    assert_eq!(app.log(), ["destroy #2", "destroy #1"]);
    assert_eq!(app.backend.node_count(), 0);
}

#[test]
fn many_writes_in_one_event_cause_one_flush_and_one_render() {
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let mut app = TestApp::new(move |_| {
        r.set(r.get() + 1);
        let a = use_signal(|| 0);
        let mut b = use_signal(|| 0);
        let c = use_signal(String::new);
        View::new()
            .child(text(format!("{a} {b} {c}")))
            .child(
                Button::new()
                    .label("go")
                    .on_tap(move |_| {
                        a.set(1);
                        b += 2;
                        c.update(|s| s.push('x'));
                    })
                    .build(),
            )
            .build()
    });
    app.log();
    assert_eq!(renders.get(), 1);

    let go = app.button("go");
    app.tap(go);
    assert_eq!(app.log(), ["request_flush"]);
    assert_eq!(renders.get(), 1, "nothing renders before the flush");
    app.flush();
    assert_eq!(renders.get(), 2);
    assert_eq!(app.log(), ["set_text #3 \"1 2 x\""]);

    // A second event before the flush runs does not request again.
    app.tap(go);
    app.tap(go);
    assert_eq!(app.log(), ["request_flush"]);
}

#[test]
fn component_that_does_not_read_a_signal_is_not_rerendered() {
    let count = Signal::new(0);
    let parent = Rc::new(Cell::new(0));
    let reader = Rc::new(Cell::new(0));
    let other = Rc::new(Cell::new(0));
    let (p, r, o) = (parent.clone(), reader.clone(), other.clone());
    let mut app = TestApp::new(move |_| {
        p.set(p.get() + 1);
        let (r, o) = (r.clone(), o.clone());
        View::new()
            .child(component(
                move |_: ()| {
                    r.set(r.get() + 1);
                    text(format!("count {count}"))
                },
                (),
            ))
            .child(component(
                move |_: ()| {
                    o.set(o.get() + 1);
                    text("static")
                },
                (),
            ))
            .build()
    });
    app.log();
    app.update(|| count.set(5));
    assert_eq!(app.log(), ["request_flush", "set_text #3 \"count 5\""]);
    assert_eq!((parent.get(), reader.get(), other.get()), (1, 2, 1));
}

#[test]
fn memo_stops_propagation_when_value_is_unchanged() {
    let n = Signal::new(2);
    let renders = Rc::new(Cell::new(0));
    let r = renders.clone();
    let mut app = TestApp::new(move |_| {
        r.set(r.get() + 1);
        let even = use_memo(move || n.get() % 2 == 0);
        text(if even.get() { "even" } else { "odd" })
    });
    app.log();
    app.update(|| n.set(4));
    assert_eq!(
        app.log(),
        Vec::<String>::new(),
        "memo unchanged: no flush needed"
    );
    assert_eq!(renders.get(), 1);
    app.update(|| n.set(5));
    assert_eq!(app.log(), ["request_flush", "set_text #2 \"odd\""]);
    assert_eq!(renders.get(), 2);
}

#[test]
fn dirty_child_inserts_at_the_right_place() {
    // The child sits between two siblings; when it re-renders on its own
    // and starts producing a node, that node goes in the middle.
    let show = Signal::new(false);
    let mut app = TestApp::new(move |_| {
        View::new()
            .child(text("a"))
            .child(component(
                move |_: ()| if show.get() { text("b") } else { VNode::Empty },
                (),
            ))
            .child(text("c"))
            .build()
    });
    app.log();
    app.update(|| show.set(true));
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "create #5 Text",
            "set_text #5 \"b\"",
            "insert #2 <- #5 @1"
        ]
    );
}

#[test]
#[should_panic(expected = "hooks must not be called conditionally")]
fn conditional_hook_panics() {
    let flag = Signal::new(true);
    let mut app = TestApp::new(move |_| {
        if flag.get() {
            use_signal(|| 0);
        }
        VNode::Empty
    });
    app.update(|| flag.set(false));
}
