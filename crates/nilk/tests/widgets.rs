//! `ui!`, builders and `#[component]` end to end, on the mock backend.

use nilk::prelude::*;
use nilk_test::TestApp;

/// The spec's Counter, written with `ui!`.
#[component]
fn CounterUi(start: i32) -> Widget {
    let mut count = use_signal(|| start);
    ui! {
        Column(children: [
            Text("Count: {count}"),
            Button(label: "+1", on_pressed: move |_| count += 1),
            if count() > 5 { Text("That's a lot") },
        ])
    }
}

/// The same component written with builders.
#[component]
fn CounterBuilders(start: i32) -> Widget {
    let mut count = use_signal(|| start);
    Column::new()
        .children(widgets![
            text!("Count: {count}"),
            Button::new().label("+1").on_pressed(move |_| count += 1),
            (count() > 5).then(|| Text::new("That's a lot")),
        ])
        .into()
}

/// Mounts `root`, presses +1 three times, returns every op.
fn run(root: Widget) -> (Vec<String>, String) {
    let mut app = TestApp::new(root);
    let mut log = app.log();
    for _ in 0..3 {
        app.press_button("+1");
        log.extend(app.log());
    }
    (log, app.tree())
}

#[test]
fn ui_and_builders_are_identical() {
    let (ui_log, ui_tree) = run(CounterUi::new().start(4).into());
    let (builder_log, builder_tree) = run(CounterBuilders::new().start(4).into());
    assert_eq!(ui_log, builder_log);
    assert_eq!(ui_tree, builder_tree);
    assert_eq!(
        ui_tree,
        "View\n  Text \"Count: 7\" [148,0 64x20]\n  Button \"+1\" [156,20 48x40]\n  \
         Text \"That's a lot\" [132,60 96x20]\n"
    );
    // The +1 that crosses 5 adds exactly one node.
    assert!(
        ui_log.contains(&"set_text #5 \"That's a lot\"".to_string()),
        "{ui_log:#?}"
    );
}

#[test]
fn components_are_used_like_widgets_in_both_syntaxes() {
    let in_ui: Widget = ui! { Column(children: [CounterUi(start: 1, key: "a")]) };
    let in_builders: Widget = Column::new()
        .children([CounterUi::new().start(1).key("a")])
        .into();
    let (a, _) = run(in_ui);
    let (b, _) = run(in_builders);
    assert_eq!(a, b);
}

#[component]
fn Card(
    title: String,
    #[props(default = 1)] step: i32,
    hint: Option<String>,
    #[props(default)] enabled: bool,
    on_change: EventHandler<i32>,
    children: Vec<Widget>,
) -> Widget {
    ui! {
        Column(children: [
            Text("{title} (step {step})"),
            if let Some(hint) = &hint { Text("hint: {hint}") },
            Button(label: "change", enabled: enabled, on_pressed: move |_| on_change.call(step)),
            {children},
        ])
    }
}

#[component]
fn Frame(child: Widget) -> Widget {
    ui! { Column(children: [Text("frame"), {child}]) }
}

#[component]
fn PropsApp() -> Widget {
    let mut total = use_signal(|| 0);
    ui! {
        Column(children: [
            Card(title: "Total {total}", on_change: move |step| total += step,
                 children: [Text("child")]),
            Card(title: "Other", step: 5, hint: "five", enabled: true, on_change: |_| {}),
            Frame(child: Text("inside")),
        ])
    }
}

#[test]
fn props_defaults_children_and_child() {
    let mut app = TestApp::new(PropsApp::new());
    assert_eq!(
        app.shape(),
        "View\n  Text \"Total 0 (step 1)\"\n  Button \"change\"\n  Text \"child\"\n  \
         Text \"Other (step 5)\"\n  Text \"hint: five\"\n  Button \"change\"\n  Text \"frame\"\n  \
         Text \"inside\"\n"
    );
    let first = app
        .backend
        .find(|k, _, _| k == nilk::NodeKind::Button)
        .unwrap();
    app.press(first);
    app.flush();
    assert!(app.tree().contains("Total 1 (step 1)"), "{}", app.tree());
}

#[derive(Clone, PartialEq)]
struct Item {
    id: u32,
    label: String,
}

#[component]
fn ListApp() -> Widget {
    let items = use_signal(Vec::<Item>::new);
    let mut next = use_signal(|| 1u32);
    ui! {
        Column(children: [
            Button(label: "add", on_pressed: move |_| {
                let id = next();
                next += 1;
                items.update(|v| v.insert(0, Item { id, label: format!("item {id}") }));
            }),
            Button(label: "clear", on_pressed: move |_| items.set(Vec::new())),
            for item in items() {
                Text("{item.label}", key: item.id)
            },
        ])
    }
}

#[test]
fn keyed_for_loop() {
    let mut app = TestApp::new(ListApp::new());
    app.press_button("add");
    app.press_button("add");
    app.log();
    app.press_button("add");
    // Prepended: only the new node is created, at the top of the list,
    // and only the rows below it get new frames.
    assert_eq!(
        app.log(),
        [
            "request_flush",
            "create #7 Text",
            "set_text #7 \"item 3\"",
            "insert #1 <- #7 @2",
            "frame #7 156,80 48x20",
            "frame #6 156,100 48x20",
            "frame #5 156,120 48x20",
        ]
    );
    app.press_button("clear");
    assert_eq!(app.diff_log().len(), 1 + 3 * 2);
    assert_eq!(app.shape(), "View\n  Button \"add\"\n  Button \"clear\"\n");
}

#[component]
fn MemoChild(n: i32) -> Widget {
    let renders = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0)));
    renders.set(renders.get() + 1);
    ui! { Text("n={n} renders={renders.get()}") }
}

#[component]
fn MemoParent() -> Widget {
    let mut tick = use_signal(|| 0);
    ui! {
        Column(children: [
            Text("tick {tick}"),
            Button(label: "tick", on_pressed: move |_| tick += 1),
            MemoChild(n: 7),
        ])
    }
}

#[test]
fn child_with_equal_props_is_not_rerendered() {
    let mut app = TestApp::new(MemoParent::new());
    app.press_button("tick");
    assert!(app.tree().contains("n=7 renders=1"), "{}", app.tree());
    assert!(app.tree().contains("tick 1"));
}

#[test]
// The messages come from the plain code; hot reload builds add their own.
#[cfg_attr(feature = "hot-reload", ignore = "checks plain builds")]
fn compile_errors() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
}
