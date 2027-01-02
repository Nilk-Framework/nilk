//! Hot reload, end to end on the mock backend: this file's own source is
//! edited as text, diffed like `cargo nilk` does, and the patches applied
//! to the running app. State must survive; only what changed is touched.
#![cfg(feature = "hot-reload")]

use nilk::__private::hot::{Message, Reply, last_reply, set_patches};
use nilk::prelude::*;
use nilk_test::TestApp;

const SOURCE: &str = include_str!("hot.rs");

// The apps come first: edits replace the first occurrence of their text.

#[component]
fn Counter() -> Widget {
    let mut count = use_signal(|| 0);
    ui! {
        Column(spacing: 12, children: [
            Text("Count: {count}"),
            Button(label: "+1", on_pressed: move |_| count += 1),
        ])
    }
}

#[component]
fn Todos() -> Widget {
    let items = use_signal(|| vec!["milk".to_string(), "eggs".to_string()]);
    let done = use_signal(|| false);
    rsx! {
        <View>
            <Text>"Shopping"</Text>
            {if done() { rsx! { <Text>"All done"</Text> } } else { Widget::Empty }}
            <SizedBox height={200}>
                <FlatList
                    data={items()}
                    render_item={|item: &String, _| <Text>"Item {item}"</Text>}
                    estimated_item_size={20}
                />
            </SizedBox>
            <Button label="Add" on_pressed={move |_| items.update(|v| v.push("tea".into()))} />
            <Button label="Done" on_pressed={move |_| done.set(true)} />
        </View>
    }
}

#[component]
fn Branches() -> Widget {
    let on = use_signal(|| false);
    let names = ["a", "b"];
    ui! {
        Column(children: [
            if on() { Text("on") } else { Text("off") },
            for name in names { Text("item {name}", key: name) },
            Button(label: "toggle", on_pressed: move |_| on.set(!on())),
        ])
    }
}

StyleSheet! {
    sheet {
        title: { font_size: 20, color: Colors::BLUE },
        card: { padding: 8, background_color: Color::new(0xFFEEEEEE) },
    }
}

#[component]
fn Styled() -> Widget {
    ui! {
        Column(cross_axis_alignment: CrossAxisAlignment::Start, children: [
            Text("Title", style: TextStyle::new().font_size(18).color(Colors::RED)),
            Container(padding: EdgeInsets::all(8), color: Colors::GREY, child: Text("Body")),
            View(style: sheet.card, children: [Text("Card", style: sheet.title)]),
        ])
    }
}

StyleSheet! {
    merged_sheet {
        base_card: { padding: 8, background_color: Colors::WHITE },
        accent_card: { padding_top: 4, background_color: Colors::BLUE },
        base_text: { font_size: 16, color: Colors::BLACK },
        accent_text: { color: Colors::WHITE },
    }
}

#[component]
fn MergedStyled() -> Widget {
    rsx! {
        <View style={[merged_sheet.base_card, merged_sheet.accent_card]}>
            <Text style={[merged_sheet.base_text, merged_sheet.accent_text]}>"Merged"</Text>
        </View>
    }
}

#[component]
fn Responsive() -> Widget {
    ui! {
        LayoutBuilder(builder: |c: BoxConstraints| {
            let mut taps = use_signal(|| 0);
            ui! {
                Column(children: [
                    Text("Room for {c.max_width}"),
                    Button(label: "taps {taps}", on_pressed: move |_| taps += 1),
                ])
            }
        })
    }
}

/// Applies the patches that turn this file into `edited` (as `cargo nilk`
/// would); `Err` if the edit needs a rebuild.
fn edit(edited: &str) -> Result<(), String> {
    let patches =
        nilk_syntax::hot::diff_file(file!(), SOURCE, edited).map_err(|e| e.to_string())?;
    set_patches(Message::new(patches));
    Ok(())
}

fn replace(edits: &[(&str, &str)]) -> String {
    let mut s = SOURCE.to_string();
    for (from, to) in edits {
        assert!(s.contains(from), "{from}");
        s = s.replacen(from, to, 1);
    }
    s
}

fn apply(app: &mut TestApp, edits: &[(&str, &str)]) {
    edit(&replace(edits)).unwrap();
    app.flush();
    assert_eq!(last_reply(), Some(Reply::Applied));
}

#[test]
fn literal_edits_keep_state_and_touch_only_what_changed() {
    let mut app = TestApp::new(Counter::new());
    app.press_button("+1");
    app.press_button("+1");
    assert!(app.tree().contains("Count: 2"), "{}", app.tree());
    app.log();

    apply(
        &mut app,
        &[
            (r#"Text("Count: {count}")"#, r#"Text("Taps: {count}!")"#),
            (r#"label: "+1""#, r#"label: "Add one""#),
        ],
    );
    // Only the two literals change; nothing is recreated.
    assert_eq!(
        app.diff_log(),
        ["set_text #3 \"Taps: 2!\"", "set_prop #4 label=\"Add one\""]
    );

    // The handler is still the compiled one, on the same state.
    app.press_button("Add one");
    assert!(app.tree().contains("Taps: 3!"), "{}", app.tree());
    app.log();

    // Patches replace each other: this one is from the source with only
    // the spacing changed, so the text edits go away.
    apply(&mut app, &[("spacing: 12", "spacing: 40")]);
    assert_eq!(
        app.log(),
        [
            "set_text #3 \"Count: 3\"",
            "set_prop #4 label=\"+1\"",
            "frame #4 156,60 48x40",
        ]
    );

    // No patches: the compiled code again.
    set_patches(Message::default());
    app.flush();
    assert!(app.tree().contains("Count: 3"), "{}", app.tree());
}

#[test]
fn structure_edits() {
    let mut app = TestApp::new(Counter::new());
    app.press_button("+1");
    apply(
        &mut app,
        &[(
            r#"Text("Count: {count}"),"#,
            r#"Row(spacing: 4, children: [Text("Count: {count}"), Text("taps")]),
            Text("Hello"),"#,
        )],
    );
    let tree = app.tree();
    assert!(tree.contains("Count: 1"), "{tree}");
    assert!(tree.contains("taps"), "{tree}");
    assert!(tree.contains("Hello"), "{tree}");
    // The button moved first.
    apply(
        &mut app,
        &[(
            r#"Text("Count: {count}"),
            Button(label: "+1", on_pressed: move |_| count += 1),"#,
            r#"Button(label: "+1", on_pressed: move |_| count += 1),
            Text("Count: {count}"),"#,
        )],
    );
    app.press_button("+1");
    assert!(app.tree().contains("Count: 2"), "{}", app.tree());
}

#[test]
fn rsx_closures_and_nested_blocks() {
    let mut app = TestApp::new(Todos::new());
    app.press_button("Add");
    apply(
        &mut app,
        &[
            (
                r#"<Text>"Item {item}"</Text>"#,
                r#"<Text>"- {item}"</Text>"#,
            ),
            (r#"<Text>"Shopping"</Text>"#, r#"<Text>"Groceries"</Text>"#),
        ],
    );
    let tree = app.tree();
    assert!(tree.contains("- tea"), "{tree}");
    assert!(tree.contains("Groceries"), "{tree}");
    app.press_button("Done");
    assert!(app.tree().contains("All done"), "{}", app.tree());
    apply(
        &mut app,
        &[(r#"<Text>"All done"</Text>"#, r#"<Text>"Finished"</Text>"#)],
    );
    assert!(app.tree().contains("Finished"), "{}", app.tree());
}

#[test]
fn if_and_for() {
    let mut app = TestApp::new(Branches::new());
    apply(
        &mut app,
        &[
            (r#"Text("off")"#, r#"Text("OFF"), Text("(tap toggle)")"#),
            (
                r#"Text("item {name}", key: name)"#,
                r#"Text("- {name}", key: name)"#,
            ),
        ],
    );
    let tree = app.tree();
    assert!(
        tree.contains("OFF") && tree.contains("(tap toggle)"),
        "{tree}"
    );
    assert!(tree.contains("- a") && tree.contains("- b"), "{tree}");
    app.press_button("toggle");
    assert!(app.tree().contains("on"), "{}", app.tree());
}

#[test]
fn rust_code_edits_need_a_rebuild() {
    assert!(edit(&replace(&[("count += 1", "count += 2")])).is_err());
    assert!(edit(&replace(&[("let names = [", "let names = [\"z\", ")])).is_err());
}

#[test]
fn problems_while_rendering_are_reported() {
    let mut app = TestApp::new(Counter::new());
    let edited = replace(&[(r#"Text("Count: {count}")"#, r#"Text("Taps: {count}")"#)]);
    let mut patches = nilk_syntax::hot::diff_file(file!(), SOURCE, &edited).unwrap();
    // A patch the compiled code can't take (as from a stale build).
    let broke = break_first_string(&mut patches);
    assert!(broke, "found the string to break");
    set_patches(Message::new(patches));
    app.flush();
    let Some(Reply::Failed(why)) = last_reply() else {
        panic!("expected a failure")
    };
    assert!(why.contains("can't replace"), "{why}");
}

/// Replaces the first string literal of the patch with a boolean.
fn break_first_string(patches: &mut [nilk::__private::hot::BlockPatch]) -> bool {
    use nilk::__private::hot::{Arg, Lit, Node};
    fn walk(nodes: &mut [Node]) -> bool {
        for n in nodes {
            if let Node::Call(c) = n {
                if let Some(p @ Some(Lit::Str(_))) = c.positional.first_mut() {
                    *p = Some(Lit::Bool(true));
                    return true;
                }
                for (_, a) in &mut c.named {
                    if let Arg::Widgets { nodes, .. } = a
                        && walk(nodes)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
    patches.iter_mut().any(|p| walk(&mut p.roots))
}

#[test]
fn value_edits() {
    let mut app = TestApp::new(Styled::new());
    app.log();
    apply(
        &mut app,
        &[
            (
                "font_size(18).color(Colors::RED)",
                "font_size(22).color(Colors::GREEN)",
            ),
            ("EdgeInsets::all(8)", "EdgeInsets::symmetric(4, 12)"),
            ("Colors::GREY", "Color::from_argb(255, 1, 2, 3)"),
            (
                "Column(cross_axis_alignment: CrossAxisAlignment::Start,",
                "Column(cross_axis_alignment: CrossAxisAlignment::Center, \
                 main_axis_alignment: MainAxisAlignment::End,",
            ),
        ],
    );
    // Restyled and moved in place: nothing is recreated.
    assert_eq!(
        app.log(),
        [
            "set_text_layout #3 \"Title\" | style=[color=#FF4CAF50 size=22]",
            "style #4 background=#FF010203",
            "frame #3 152.5,527.5 55x27.5",
            "frame #4 160,555 40x44",
            "frame #5 4,12 32x20",
            "frame #6 152,599 56x41",
        ]
    );
}

#[test]
fn style_sheet_edits() {
    let mut app = TestApp::new(Styled::new());
    app.log();
    apply(
        &mut app,
        &[
            (
                "title: { font_size: 20, color: Colors::BLUE }",
                "title: { font_size: 24, color: Colors::RED, font_weight: FontWeight::BOLD }",
            ),
            ("Color::new(0xFFEEEEEE)", "Colors::YELLOW"),
        ],
    );
    assert_eq!(
        app.log(),
        [
            "style #6 decoration=color #FFFFEB3B",
            "set_text_layout #8 \"Card\" | style=[color=#FFF44336 size=24 w700]",
            "frame #6 0,58.5 64x46",
            "frame #8 8,8 48x30",
        ]
    );
}

#[test]
fn value_edits_that_need_a_rebuild() {
    // A property removed, an entry renamed or added: the sheet's struct
    // or Rust code changes.
    assert!(edit(&replace(&[("font_size: 20, ", "")])).is_err());
    assert!(edit(&replace(&[("card: {", "panel: {")])).is_err());
    // A user's constant is Rust code.
    assert!(edit(&replace(&[("color: Colors::GREY", "color: GREY")])).is_err());
    // An unknown value: the app can't evaluate it, and says so.
    let mut app = TestApp::new(Styled::new());
    edit(&replace(&[("Colors::GREY", "Palette::GREY")])).unwrap();
    app.flush();
    let Some(Reply::Failed(why)) = last_reply() else {
        panic!("expected a failure")
    };
    assert!(why.contains("Palette::GREY"), "{why}");
}

#[test]
fn inserting_a_widget_keeps_its_siblings() {
    let mut app = TestApp::new(Counter::new());
    app.press_button("+1");
    app.log();
    apply(
        &mut app,
        &[(
            r#"Text("Count: {count}"),"#,
            r#"Text("Count: {count}"), Text("Hello"),"#,
        )],
    );
    // Only the new text is created; the button (#4) just moves down.
    assert_eq!(
        app.log(),
        [
            "create #5 Text",
            "set_text #5 \"Hello\"",
            "insert #1 <- #5 @1",
            "frame #5 160,32 40x20",
            "frame #4 156,64 48x40",
        ]
    );
    app.press_button("+1");
    assert!(app.tree().contains("Count: 2"), "{}", app.tree());
}

#[test]
fn style_sheet_edits_update_merged_style_arrays() {
    let mut app = TestApp::new(MergedStyled::new());
    app.log();
    apply(
        &mut app,
        &[
            (
                "accent_card: { padding_top: 4, background_color: Colors::BLUE }",
                "accent_card: { padding_top: 12, background_color: Colors::GREEN }",
            ),
            (
                "accent_text: { color: Colors::WHITE }",
                "accent_text: { color: Colors::RED, font_weight: FontWeight::BOLD }",
            ),
        ],
    );
    let log = app.log();
    assert!(
        log.iter()
            .any(|op| op.contains(&format!("decoration=color {}", Colors::GREEN))),
        "{log:?}"
    );
    assert!(
        log.iter().any(|op| op.contains("size=16")
            && op.contains(&format!("color={}", Colors::RED))
            && op.contains("w700")),
        "{log:?}"
    );
}

#[test]
fn layout_builder_closures() {
    let mut app = TestApp::with_window(Responsive::new(), nilk::Size::new(400, 800));
    app.press_button("taps 0");
    apply(&mut app, &[("Room for {c", "Up to {c")]);
    assert!(app.tree().contains("Up to 400"), "{}", app.tree());
    assert!(app.tree().contains("taps 1"), "{}", app.tree());
}
