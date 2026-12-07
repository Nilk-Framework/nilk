//! `rsx!`, `StyleSheet!` and the React Native-style widgets, on the mock
//! backend. The main property: whichever way an app is written (builders,
//! `ui!` or `rsx!`), it emits exactly the same native operations.

use std::rc::Rc;

use nilk::prelude::*;
use nilk::{Event, NodeKind, Size};
use nilk_test::TestApp;

// ---------------------------------------------------------------------------
// The counter from nilk.dev, in all three styles, exactly as published.

#[component]
fn CounterBuilders() -> Widget {
    let mut count = use_signal(|| 0);
    Column::new()
        .spacing(12.0)
        .children(widgets![
            text!("Count: {count}"),
            Button::new().label("+1").on_pressed(move |_| count += 1),
        ])
        .into()
}

#[component]
fn CounterUi() -> Widget {
    let mut count = use_signal(|| 0);
    ui! {
        Column(spacing: 12, children: [
            Text("Count: {count}"),
            Button(
                label: "+1",
                on_pressed: move |_| count += 1,
            ),
        ])
    }
}

#[component]
fn CounterRsx() -> Widget {
    let mut count = use_signal(|| 0);
    rsx! {
        <View style={styles.container}>
            <Text>"Count: {count}"</Text>
            <Button
                label="+1"
                on_press={move |_| count += 1}
            />
        </View>
    }
}

StyleSheet! {
    styles {
        container: { gap: 12 },
    }
}

/// Mounts `root`, presses +1 three times, returns every op and the tree.
fn press_three_times(root: Widget) -> (Vec<String>, String) {
    let mut app = TestApp::new(root);
    let mut log = app.log();
    for _ in 0..3 {
        app.press_button("+1");
        log.extend(app.log());
    }
    (log, app.tree())
}

#[test]
fn the_three_styles_emit_identical_ops() {
    let (builders, builders_tree) = press_three_times(CounterBuilders::new().into());
    let (ui, ui_tree) = press_three_times(CounterUi::new().into());
    let (rsx, rsx_tree) = press_three_times(CounterRsx::new().into());
    assert_eq!(builders, ui);
    assert_eq!(ui, rsx);
    assert_eq!(builders_tree, ui_tree);
    assert_eq!(ui_tree, rsx_tree);
    assert!(rsx_tree.contains("Text \"Count: 3\""), "{rsx_tree}");
}

// ---------------------------------------------------------------------------
// Everything else rsx! supports, against the same app in ui!.

#[derive(Clone, Copy, PartialEq)]
struct Item {
    id: u32,
    name: &'static str,
}

fn items() -> Vec<Item> {
    vec![
        Item { id: 1, name: "one" },
        Item { id: 2, name: "two" },
        Item {
            id: 3,
            name: "three",
        },
    ]
}

#[component]
fn Card(title: String, children: Vec<Widget>) -> Widget {
    ui! {
        Column(children: [
            Text(title.clone()),
            { children.clone() },
        ])
    }
}

#[component]
fn KitchenUi() -> Widget {
    let on = use_signal(|| false);
    let list = items();
    ui! {
        Column(cross_axis_alignment: CrossAxisAlignment::Stretch, children: [
            Container(padding: EdgeInsets::all(8), color: Colors::WHITE,
                child: Text("Header", style: TextStyle::new().font_size(20))),
            GestureDetector(on_tap: move |_| on.set(!on()), child: Text("toggle")),
            if on() { Text("on") } else { Text("off") },
            for item in list.clone() { Text("{item.name}", key: item.id) },
            Card(title: "Card".to_string(), children: [Text("inside"), Text("also")]),
            Fragment(children: [Text("a"), Text("b")]),
            Image::network("https://example.com/x.png", height: 40),
            SizedBox(height: 300, child: ListView::builder(
                item_count: 20,
                item_builder: |i| Text("row {i}"),
            )),
        ])
    }
}

#[component]
fn KitchenRsx() -> Widget {
    let on = use_signal(|| false);
    let list = items();
    rsx! {
        <Column cross_axis_alignment={CrossAxisAlignment::Stretch}>
            <Container padding={EdgeInsets::all(8)} color={Colors::WHITE}>
                <Text style={TextStyle::new().font_size(20)}>"Header"</Text>
            </Container>
            <GestureDetector on_tap={move |_| on.set(!on())}>
                <Text>"toggle"</Text>
            </GestureDetector>
            if on() { <Text>"on"</Text> } else { <Text>"off"</Text> }
            for item in list.clone() { <Text key={item.id}>"{item.name}"</Text> }
            <Card title={"Card".to_string()}>
                <Text>"inside"</Text>
                <Text>"also"</Text>
            </Card>
            <>
                <Text>"a"</Text>
                <Text>"b"</Text>
            </>
            <Image::network("https://example.com/x.png") height={40} />
            <SizedBox height={300}>
                <ListView::builder
                    item_count={20}
                    item_builder={|i| <Text>"row {i}"</Text>}
                />
            </SizedBox>
        </Column>
    }
}

fn kitchen_script(root: Widget) -> (Vec<String>, String) {
    let mut app = TestApp::new(root);
    let mut log = app.log();
    let image = app.nth(NodeKind::Image, 0);
    app.send(image, Event::ImageLoaded(Size::new(80, 40)));
    log.extend(app.log());
    let toggle = app.backend.parent(app.text_node("toggle")).unwrap();
    app.tap(toggle, 1.0, 1.0);
    log.extend(app.log());
    let sv = app.scroll_view(0);
    app.scroll(sv, 200.0);
    log.extend(app.log());
    (log, app.tree())
}

#[test]
fn rsx_matches_ui_for_every_feature() {
    let (ui, ui_tree) = kitchen_script(KitchenUi::new().into());
    let (rsx, rsx_tree) = kitchen_script(KitchenRsx::new().into());
    assert_eq!(ui, rsx);
    assert_eq!(ui_tree, rsx_tree);
    for text in ["Header", "on", "three", "inside", "also", "a", "b", "row 0"] {
        assert!(
            rsx_tree.contains(&format!("\"{text}\"")),
            "{text}: {rsx_tree}"
        );
    }
}

#[test]
fn a_text_can_take_an_expression() {
    let label = "from a variable";
    let a = TestApp::new(rsx! { <Text>{label}</Text> }).tree();
    let b = TestApp::new(ui! { Text(label) }).tree();
    assert_eq!(a, b);
}

#[test]
fn several_root_elements_make_a_fragment() {
    let a = TestApp::new(rsx! { <Text>"a"</Text> <Text>"b"</Text> }).tree();
    let b = TestApp::new(ui! { Text("a"), Text("b") }).tree();
    assert_eq!(a, b);
}

// ---------------------------------------------------------------------------
// View and Style.

/// The ops a widget emits when mounted.
fn ops(w: impl Into<Widget>) -> (Vec<String>, String) {
    let mut app = TestApp::new(w.into());
    (app.log(), app.tree())
}

#[test]
fn a_view_is_only_the_widgets_its_style_needs() {
    // gap and alignment only: a plain Column.
    assert_eq!(
        ops(View::new()
            .style(
                Style::new()
                    .gap(8)
                    .justify_content(JustifyContent::Center)
                    .align_items(AlignItems::Stretch)
            )
            .children([Text::new("x")])),
        ops(Column::new()
            .spacing(8)
            .main_axis_alignment(MainAxisAlignment::Center)
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .children([Text::new("x")])),
    );
    // A row.
    assert_eq!(
        ops(View::new()
            .style(Style::new().flex_direction(FlexDirection::Row))
            .children([Text::new("a"), Text::new("b")])),
        ops(Row::new().children([Text::new("a"), Text::new("b")])),
    );
}

#[test]
fn a_styled_view_is_container_padding_opacity_and_expanded() {
    let style = Style::new()
        .padding(16)
        .padding_horizontal(24)
        .padding_top(4)
        .margin(10)
        .background_color(Colors::WHITE)
        .border_radius(12)
        .border_width(1)
        .border_color(Colors::GREY)
        .width(200)
        .height(120)
        .opacity(0.5)
        .flex(2);
    let view = View::new().style(style).children([Text::new("x")]);
    let by_hand = Expanded::new().flex(2).child(
        Padding::new().padding(EdgeInsets::all(10)).child(
            Opacity::new().opacity(0.5).child(
                Container::new()
                    // top: padding_top; left/right: padding_horizontal;
                    // bottom: padding.
                    .padding(EdgeInsets::only(24, 4, 24, 16))
                    .decoration(
                        BoxDecoration::new()
                            .color(Colors::WHITE)
                            .border_radius(BorderRadius::circular(12))
                            .border(Border::all(Colors::GREY, 1)),
                    )
                    .width(200)
                    .height(120)
                    .child(Column::new().children([Text::new("x")])),
            ),
        ),
    );
    assert_eq!(
        ops(Row::new().children([Widget::from(view)])),
        ops(Row::new().children([Widget::from(by_hand)]))
    );
}

#[test]
fn text_takes_a_style_from_a_style_sheet() {
    StyleSheet! {
        text_styles {
            title: { font_size: 24, font_weight: FontWeight::BOLD, color: Colors::INDIGO, text_align: TextAlign::Center },
        }
    }
    assert_eq!(
        ops(rsx! { <Text style={text_styles.title}>"Hi"</Text> }),
        ops(Text::new("Hi")
            .style(
                TextStyle::new()
                    .font_size(24)
                    .font_weight(FontWeight::BOLD)
                    .color(Colors::INDIGO)
            )
            .text_align(TextAlign::Center)),
    );
}

#[test]
fn style_sheets_have_several_entries_and_can_be_public() {
    mod theme {
        use nilk::prelude::*;
        StyleSheet! {
            pub sheet {
                card: { padding: 12, background_color: Colors::WHITE },
                row: { flex_direction: FlexDirection::Row, gap: 4 },
            }
        }
    }
    assert_eq!(theme::sheet.card.padding.all, Some(12.0));
    assert_eq!(theme::sheet.row.flex_direction, Some(FlexDirection::Row));
    assert_eq!(theme::sheet.row.gap, Some(4.0));
}

// ---------------------------------------------------------------------------
// TextInput, FlatList, Button::on_press.

#[component]
fn InputRn() -> Widget {
    let name = use_signal(String::new);
    let submitted = use_signal(String::new);
    rsx! {
        <View>
            <TextInput
                value={name()}
                on_change_text={move |s| name.set(s)}
                on_submit_editing={move |s| submitted.set(s)}
                placeholder="Your name"
                keyboard_type={TextInputType::Text}
                return_key_type={TextInputAction::Done}
                secure_text_entry
            />
            <Text>"{submitted}"</Text>
        </View>
    }
}

#[component]
fn InputFlutter() -> Widget {
    let name = use_signal(String::new);
    let submitted = use_signal(String::new);
    ui! {
        Column(children: [
            TextField(
                value: name(),
                on_changed: move |s| name.set(s),
                on_submitted: move |s| submitted.set(s),
                decoration: InputDecoration::new().hint_text("Your name"),
                keyboard_type: TextInputType::Text,
                text_input_action: TextInputAction::Done,
                obscure_text: true,
            ),
            Text("{submitted}"),
        ])
    }
}

fn type_and_submit(root: Widget) -> (Vec<String>, String) {
    let mut app = TestApp::new(root);
    let mut log = app.log();
    app.type_text(app.field(0), "Ada");
    app.submit(app.field(0));
    log.extend(app.log());
    (log, app.tree())
}

#[test]
fn text_input_is_a_text_field() {
    let (rn, rn_tree) = type_and_submit(InputRn::new().into());
    let (flutter, flutter_tree) = type_and_submit(InputFlutter::new().into());
    assert_eq!(rn, flutter);
    assert_eq!(rn_tree, flutter_tree);
    assert!(rn_tree.contains("Text \"Ada\""), "{rn_tree}");
}

#[component]
fn ListRn() -> Widget {
    let data: Rc<[Item]> = items().repeat(20).into();
    rsx! {
        <SizedBox height={200}>
            <FlatList
                data={data.clone()}
                render_item={|item: &Item, i| <Text>"{i}: {item.name}"</Text>}
                item_separator={|_| <SizedBox height={1} />}
                estimated_item_size={20}
            />
        </SizedBox>
    }
}

#[component]
fn ListFlutter() -> Widget {
    let data: Rc<[Item]> = items().repeat(20).into();
    let n = data.len();
    ui! {
        SizedBox(height: 200, child: ListView::separated(
            item_count: n,
            item_builder: move |i| Text("{i}: {data[i].name}"),
            separator_builder: |_| SizedBox(height: 1),
            estimated_item_extent: 20,
        ))
    }
}

fn scroll_down(root: Widget) -> (Vec<String>, String) {
    let mut app = TestApp::new(root);
    let mut log = app.log();
    let sv = app.scroll_view(0);
    for step in 1..=5 {
        app.scroll(sv, step as f32 * 150.0);
        log.extend(app.log());
    }
    (log, app.tree())
}

#[test]
fn flat_list_is_a_list_view() {
    let (rn, rn_tree) = scroll_down(ListRn::new().into());
    let (flutter, flutter_tree) = scroll_down(ListFlutter::new().into());
    assert_eq!(rn, flutter);
    assert_eq!(rn_tree, flutter_tree);
}

#[test]
fn flat_list_calls_on_end_reached() {
    #[component]
    fn Paged() -> Widget {
        let mut pages = use_signal(|| 1);
        let data: Vec<u32> = (0..pages() * 30).collect();
        rsx! {
            <SizedBox height={200}>
                <FlatList
                    data={data}
                    render_item={|n: &u32, _| <Text>"item {n}"</Text>}
                    on_end_reached={move |_| pages += 1}
                />
            </SizedBox>
        }
    }
    let mut app = TestApp::new(Paged::new());
    let sv = app.scroll_view(0);
    let end = app.backend.max_scroll(sv);
    app.scroll(sv, end);
    // A second page arrived: the list is longer than before.
    assert!(app.backend.max_scroll(sv) > end);
}

#[test]
fn on_press_is_on_pressed() {
    let run = |root: Widget| {
        let mut app = TestApp::new(root);
        app.press_button("go");
        app.tree()
    };
    let rn = {
        #[component]
        fn A() -> Widget {
            let mut n = use_signal(|| 0);
            rsx! { <View><Button label="go" on_press={move |_| n += 1} /><Text>"{n}"</Text></View> }
        }
        run(A::new().into())
    };
    let flutter = {
        #[component]
        fn B() -> Widget {
            let mut n = use_signal(|| 0);
            ui! { Column(children: [Button(label: "go", on_pressed: move |_| n += 1), Text("{n}")]) }
        }
        run(B::new().into())
    };
    assert_eq!(rn, flutter);
    assert!(rn.contains("Text \"1\""), "{rn}");
}
