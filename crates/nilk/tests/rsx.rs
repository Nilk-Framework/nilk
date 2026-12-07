//! `rsx!` and `#[component]` end to end, on the mock backend.

use nilk::prelude::*;
use nilk_test::TestApp;

#[component]
fn Counter(start: i32) -> Element {
    let mut count = use_signal(|| start);
    rsx! {
        View {
            Text { "Count: {count}" }
            Button { label: "+1", on_tap: move |_| count += 1 }
            if count.get() > 5 {
                Text { "That's a lot of taps" }
            }
        }
    }
}

#[component]
fn App() -> Element {
    rsx! { Counter { start: 4 } }
}

#[test]
fn counter_target_syntax() {
    let mut app = TestApp::new(App);
    assert_eq!(
        app.tree(),
        "View\n  View\n    Text \"Count: 4\"\n    Button \"+1\"\n"
    );
    app.log();
    app.tap_button("+1");
    assert_eq!(app.log(), ["request_flush", "set_text #3 \"Count: 5\""]);
    app.tap_button("+1");
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "set_text #3 \"Count: 6\"",
            "create #5 Text",
            "set_text #5 \"That's a lot of taps\"",
            "insert #2 <- #5 @2",
        ]
    );
}

#[component]
fn Labeled(
    label: String,
    #[props(default = 1)] step: i32,
    hint: Option<String>,
    #[props(default)] enabled: bool,
    on_change: EventHandler<i32>,
    children: Element,
) -> Element {
    rsx! {
        View {
            Text { "{label} (step {step})" }
            if let Some(hint) = &hint {
                Text { "hint: {hint}" }
            }
            Button { label: "change", enabled: enabled, on_tap: move |_| on_change.call(step) }
            {children}
        }
    }
}

#[component]
fn PropsApp() -> Element {
    let mut total = use_signal(|| 0);
    rsx! {
        Labeled {
            label: "Total {total}",
            on_change: move |step| total += step,
            Text { "child" }
        }
        Labeled { label: "Other", step: 5, hint: "five", enabled: true, on_change: |_| {} }
    }
}

#[test]
fn component_props_defaults_and_children() {
    let mut app = TestApp::new(PropsApp);
    assert_eq!(
        app.tree(),
        "View\n  View\n    Text \"Total 0 (step 1)\"\n    Button \"change\"\n    Text \"child\"\n  \
         View\n    Text \"Other (step 5)\"\n    Text \"hint: five\"\n    Button \"change\"\n"
    );
    let first = app
        .backend
        .find(|k, _, _| k == nilk::NodeKind::Button)
        .unwrap();
    app.tap(first);
    app.flush();
    assert!(app.tree().contains("Total 1 (step 1)"), "{}", app.tree());
}

#[derive(Clone, PartialEq)]
struct Item {
    id: u32,
    label: String,
}

#[component]
fn ListApp() -> Element {
    let items = use_signal(Vec::<Item>::new);
    let mut next = use_signal(|| 1u32);
    rsx! {
        View {
            Button {
                label: "add",
                on_tap: move |_| {
                    let id = next.get();
                    next += 1;
                    items.update(|v| v.insert(0, Item { id, label: format!("item {id}") }));
                }
            }
            Button { label: "clear", on_tap: move |_| items.set(Vec::new()) }
            for item in items.get() {
                Text { key: item.id, "{item.label}" }
            }
        }
    }
}

#[test]
fn keyed_for_loop() {
    let mut app = TestApp::new(ListApp);
    app.log();
    app.tap_button("add");
    app.tap_button("add");
    app.log();
    app.tap_button("add");
    // Prepended: only the new node is created and inserted at the top of
    // the list (after the two buttons).
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "create #7 Text",
            "set_text #7 \"item 3\"",
            "insert #2 <- #7 @2",
        ]
    );
    app.tap_button("clear");
    assert_eq!(app.log().len(), 1 + 3 * 2);
    assert_eq!(
        app.tree(),
        "View\n  View\n    Button \"add\"\n    Button \"clear\"\n"
    );
}

#[component]
fn MemoChild(n: i32) -> Element {
    let renders = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0)));
    renders.set(renders.get() + 1);
    rsx! { Text { "n={n} renders={renders.get()}" } }
}

#[component]
fn MemoParent() -> Element {
    let mut tick = use_signal(|| 0);
    rsx! {
        View {
            Text { "tick {tick}" }
            Button { label: "tick", on_tap: move |_| tick += 1 }
            MemoChild { n: 7 }
        }
    }
}

#[test]
fn child_with_equal_props_is_not_rerendered() {
    let mut app = TestApp::new(MemoParent);
    app.tap_button("tick");
    assert!(app.tree().contains("n=7 renders=1"), "{}", app.tree());
    assert!(app.tree().contains("tick 1"));
}

#[test]
fn compile_errors() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
}
