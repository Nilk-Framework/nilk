//! Native navigation on the mock backend: results, modals, headers and
//! insets, predictive back, native pops, tabs, deep links, saved stacks,
//! and the Flutter and React Native forms.

use nilk::prelude::*;
use nilk::{NodeKind, PropValue, Size, WindowMetrics};
use nilk_test::{BAR_HEIGHT, TestApp, WINDOW};
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
enum Route {
    List,
    Edit(u32),
}

// ---------------------------------------------------------------------------
// Results and modals

#[component]
fn List() -> Widget {
    let nav = use_navigator::<Route>();
    let saved = use_signal(|| String::from("none"));
    ui! {
        Column(children: [
            Text("List, saved {saved}"),
            Button(label: "edit", on_pressed: move |_| {
                spawn_then(nav.push_for_result::<String>(Route::Edit(1)), move |r| {
                    saved.set(r.unwrap_or_else(|| "cancelled".into()));
                });
            }),
            Button(label: "new", on_pressed: move |_| {
                spawn_then(nav.present_for_result::<String>(Route::Edit(2)), move |r| {
                    saved.set(r.unwrap_or_else(|| "cancelled".into()));
                });
            }),
        ])
    }
}

#[component]
fn Edit(id: u32) -> Widget {
    let nav = use_navigator::<Route>();
    use_screen_options(ScreenOptions::new().title(format!("Edit {id}")));
    ui! {
        Column(children: [
            Text("Edit {id}"),
            Button(label: "save", on_pressed: move |_| { nav.pop_with(format!("note {id}")); }),
            Button(label: "wrong type", on_pressed: move |_| { nav.pop_with(7u8); }),
        ])
    }
}

fn notes(route: &Route) -> Widget {
    match route {
        Route::List => ui! { List() },
        Route::Edit(id) => ui! { Edit(id: *id) },
    }
}

#[component]
fn Notes() -> Widget {
    ui! { Navigator(initial: Route::List, header: true, builder: notes) }
}

#[test]
fn a_screen_returns_a_result() {
    let mut app = TestApp::new(Notes::new());
    app.press_button("edit");
    assert!(app.shape().contains("Edit 1"), "{}", app.shape());
    app.press_button("save");
    app.settle();
    assert!(
        app.shape().contains("List, saved note 1"),
        "{}",
        app.shape()
    );
}

#[test]
fn back_gives_no_result() {
    let mut app = TestApp::new(Notes::new());
    app.press_button("edit");
    assert!(app.back());
    app.settle();
    assert!(
        app.shape().contains("List, saved cancelled"),
        "{}",
        app.shape()
    );
}

#[test]
fn a_result_of_the_wrong_type_is_dropped() {
    let mut app = TestApp::new(Notes::new());
    app.press_button("edit");
    app.press_button("wrong type");
    app.settle();
    assert!(
        app.shape().contains("List, saved cancelled"),
        "{}",
        app.shape()
    );
}

#[test]
fn a_modal_is_presented_and_returns_a_result() {
    let mut app = TestApp::new(Notes::new());
    app.log();
    app.press_button("new");
    let log = app.diff_log();
    assert!(log.iter().any(|l| l.ends_with("modal=true")), "{log:?}");
    assert!(
        app.shape().contains("Screen \"Edit 2\" header modal"),
        "{}",
        app.shape()
    );
    app.press_button("save");
    app.settle();
    assert!(
        app.shape().contains("List, saved note 2"),
        "{}",
        app.shape()
    );
}

// ---------------------------------------------------------------------------
// Headers, insets and the safe area

#[component]
fn Safe(label: String) -> Widget {
    ui! { SafeArea(child: Text(label)) }
}

#[component]
fn Headers() -> Widget {
    ui! {
        Navigator(initial: Route::List, header: true, builder: |route: &Route| match route {
            Route::List => ui! { Safe(label: "with header") },
            Route::Edit(_) => ui! { Bare() },
        })
    }
}

#[component]
fn Bare() -> Widget {
    use_screen_options(ScreenOptions::new().header(false));
    ui! { Safe(label: "without header") }
}

fn with_notch(app: &mut TestApp) {
    app.set_window(WindowMetrics {
        size: WINDOW,
        safe_area: EdgeInsets::only(0, 24, 0, 16),
        ..WindowMetrics::default()
    });
}

#[test]
fn a_header_insets_the_screen_and_its_safe_area() {
    let mut app = TestApp::new(Headers::new());
    with_notch(&mut app);
    let text = app.text_node("with header");
    // Below the header; the header already covers the status bar, so the
    // SafeArea adds nothing at the top (only the bottom's 16).
    assert_eq!(app.frame(text).y, BAR_HEIGHT, "{}", app.tree());
    assert!(app.shape().contains("Screen header"), "{}", app.shape());
}

#[component]
fn HeaderApp() -> Widget {
    ui! {
        Navigator(initial: Route::List, header: true, builder: |route: &Route| match route {
            Route::List => ui! { Opener() },
            Route::Edit(_) => ui! { Bare() },
        })
    }
}

#[component]
fn Opener() -> Widget {
    let nav = use_navigator::<Route>();
    ui! {
        Column(children: [
            Safe(label: "list"),
            Button(label: "push", on_pressed: move |_| nav.push(Route::Edit(1))),
        ])
    }
}

#[test]
fn a_screen_without_a_header_keeps_the_safe_area() {
    let mut app = TestApp::new(HeaderApp::new());
    with_notch(&mut app);
    app.press_button("push");
    let text = app.text_node("without header");
    // The status bar's 24 is still unsafe inside a screen with no header.
    assert_eq!(app.frame(text).y, 24.0, "{}", app.tree());
    assert!(
        !app.shape().contains("Screen header\n      Text \"without"),
        "{}",
        app.shape()
    );
}

#[test]
fn screen_options_set_the_title() {
    let mut app = TestApp::new(Notes::new());
    app.press_button("edit");
    assert!(
        app.shape().contains("Screen \"Edit 1\" header"),
        "{}",
        app.shape()
    );
}

// ---------------------------------------------------------------------------
// Back target and native pops

#[test]
fn the_back_target_is_the_navigator_that_would_pop() {
    let mut app = TestApp::new(Notes::new());
    assert_eq!(app.backend.back_target, None);
    app.press_button("edit");
    let nav = app.nth(NodeKind::Navigator, 0);
    assert_eq!(app.backend.back_target, Some(nav));
    assert!(app.back());
    assert_eq!(app.backend.back_target, None);
}

#[component]
fn Guarded() -> Widget {
    use_back_handler(|| false);
    ui! { Text("guarded") }
}

#[component]
fn GuardedApp() -> Widget {
    ui! {
        Navigator(initial: Route::List, builder: |route: &Route| match route {
            Route::List => ui! { Opener() },
            Route::Edit(_) => ui! { Guarded() },
        })
    }
}

#[test]
fn a_screen_back_handler_hides_the_back_target() {
    let mut app = TestApp::new(GuardedApp::new());
    app.press_button("push");
    // The screen's own handler might do anything: no predictive pop.
    assert_eq!(app.backend.back_target, None);
    // It returns false, so back still pops.
    assert!(app.back());
    assert!(app.shape().contains("list"), "{}", app.shape());
}

#[test]
fn a_native_pop_updates_the_stack_without_sending_it_back() {
    let mut app = TestApp::new(Notes::new());
    app.press_button("edit");
    app.log();
    app.pop_natively(0, 1);
    let log = app.diff_log();
    assert!(!log.iter().any(|l| l.starts_with("stack")), "{log:?}");
    assert!(log.iter().any(|l| l.starts_with("destroy")), "{log:?}");
    app.settle();
    assert!(
        app.shape().contains("List, saved cancelled"),
        "{}",
        app.shape()
    );
}

// ---------------------------------------------------------------------------
// Tabs

#[component]
fn Counter(name: String) -> Widget {
    let mut n = use_signal(|| 0);
    ui! {
        Column(children: [
            Safe(label: "{name} {n}"),
            Button(label: "+ {name}", on_pressed: move |_| n += 1),
        ])
    }
}

#[component]
fn Chooser() -> Widget {
    let tabs = use_tabs();
    ui! { Button(label: "to b", on_pressed: move |_| tabs.select(1)) }
}

#[component]
fn TabsApp() -> Widget {
    ui! {
        Tabs(children: [
            Tab(title: "A", child: Column(children: [Counter(name: "a"), Chooser()])),
            Tab(title: "B", child: Counter(name: "b")),
        ])
    }
}

#[test]
fn tabs_show_one_tab_and_keep_the_others() {
    let mut app = TestApp::new(TabsApp::new());
    with_notch(&mut app);
    assert!(app.shape().contains("Screen \"A\"\n"), "{}", app.shape());
    assert!(
        app.shape().contains("Screen \"B\" hidden"),
        "{}",
        app.shape()
    );
    assert!(app.shape().contains("Tabs"), "{}", app.shape());
    app.press_button("+ a");
    app.select_tab(0, 1);
    assert!(
        app.shape().contains("Screen \"A\" hidden"),
        "{}",
        app.shape()
    );
    assert!(app.shape().contains("b 0"), "{}", app.shape());
    app.select_tab(0, 0);
    assert!(app.shape().contains("a 1"), "{}", app.shape());
    app.press_button("to b");
    assert!(app.shape().contains("b 0"), "{}", app.shape());
    let tabs = app.nth(NodeKind::Tabs, 0);
    assert_eq!(app.backend.prop(tabs, "selected"), Some(&PropValue::Int(1)));
}

#[test]
fn a_tab_bar_insets_its_tabs() {
    let mut app = TestApp::new(TabsApp::new());
    with_notch(&mut app);
    let text = app.text_node("a 0");
    // The status bar is still unsafe at the top; the tab bar covers the
    // bottom one.
    assert_eq!(app.frame(text).y, 24.0, "{}", app.tree());
    let screen = app.nth(NodeKind::Screen, 0);
    assert_eq!(
        app.frame(screen),
        nilk::Rect::new(0.0, 0.0, WINDOW.width, WINDOW.height)
    );
    let button = app.button("+ a");
    assert!(app.frame(button).y < WINDOW.height - BAR_HEIGHT);
}

// ---------------------------------------------------------------------------
// Deep links

fn parse(url: &str) -> Option<Vec<Route>> {
    let id = url.strip_prefix("notes://edit/")?.parse().ok()?;
    Some(vec![Route::List, Route::Edit(id)])
}

#[component]
fn Linked() -> Widget {
    let links = use_signal(Vec::<String>::new);
    use_deep_link(move |url| links.update(|l| l.push(url.to_owned())));
    ui! {
        Column(children: [
            Text("links {links.with(|l| l.join(\",\"))}"),
            Expanded(child: Navigator(initial: Route::List, builder: notes, deep_link: parse)),
        ])
    }
}

#[test]
fn a_link_that_starts_the_app_opens_its_screens() {
    let mut app = TestApp::opened_with(Linked::new(), "notes://edit/5");
    assert!(app.shape().contains("Edit 5"), "{}", app.shape());
    assert!(
        app.shape().contains("links notes://edit/5"),
        "{}",
        app.shape()
    );
    assert!(app.back());
    assert!(app.shape().contains("List, saved none"), "{}", app.shape());
}

#[test]
fn a_link_while_running_replaces_the_stack() {
    let mut app = TestApp::new(Linked::new());
    assert!(app.shape().contains("links \"\n"), "{}", app.shape());
    app.open_url("notes://edit/9");
    assert!(app.shape().contains("Edit 9"), "{}", app.shape());
    assert!(
        app.shape().contains("links notes://edit/9"),
        "{}",
        app.shape()
    );
    app.open_url("other://x");
    assert!(app.shape().contains("Edit 9"), "{}", app.shape());
    assert!(
        app.shape().contains("links notes://edit/9,other://x"),
        "{}",
        app.shape()
    );
}

#[component]
fn LinkedTabs() -> Widget {
    ui! {
        Tabs(children: [
            Tab(title: "Notes", child: Navigator(initial: Route::List, builder: notes, deep_link: parse)),
            Tab(title: "B", child: Counter(name: "b")),
        ])
    }
}

#[test]
fn a_link_brings_its_tab_forward() {
    let mut app = TestApp::new(LinkedTabs::new());
    app.select_tab(0, 1);
    assert!(
        app.shape().contains("Screen \"Notes\" hidden"),
        "{}",
        app.shape()
    );
    app.open_url("notes://edit/3");
    assert!(
        app.shape().contains("Screen \"B\" hidden"),
        "{}",
        app.shape()
    );
    assert!(app.shape().contains("Edit 3"), "{}", app.shape());
}

// ---------------------------------------------------------------------------
// Saved stacks

#[component]
fn SavedNotes() -> Widget {
    ui! { Navigator(initial: Route::List, builder: notes, saved: "notes") }
}

#[test]
fn a_saved_stack_comes_back_after_process_death() {
    let saved = {
        let mut app = TestApp::new(SavedNotes::new());
        app.press_button("edit");
        app.save_state()
    };
    let mut app = TestApp::restored(SavedNotes::new(), &saved);
    assert!(app.shape().contains("Edit 1"), "{}", app.shape());
    assert!(app.back());
    assert!(app.shape().contains("List"), "{}", app.shape());
}

// ---------------------------------------------------------------------------
// Flutter

#[component]
fn FlutterHome() -> Widget {
    let nav = Navigator::of();
    let answer = use_signal(|| String::from("?"));
    ui! {
        Column(children: [
            Text("home {answer}"),
            Button(label: "ask", on_pressed: move |_| {
                let route = PageRoute::new(|| ui! { FlutterQuestion() });
                spawn_then(nav.push_for_result::<bool>(route), move |r| {
                    answer.set(format!("{r:?}"));
                });
            }),
        ])
    }
}

#[component]
fn FlutterQuestion() -> Widget {
    let nav = Navigator::of();
    ui! { Button(label: "yes", on_pressed: move |_| { nav.pop_with(true); }) }
}

#[component]
fn FlutterApp() -> Widget {
    ui! { Navigator(home: || ui! { FlutterHome() }) }
}

#[test]
fn flutter_style_navigation() {
    let mut app = TestApp::new(FlutterApp::new());
    app.press_button("ask");
    app.press_button("yes");
    app.settle();
    assert!(app.shape().contains("home Some(true)"), "{}", app.shape());
}

// ---------------------------------------------------------------------------
// React Native

#[derive(Clone, PartialEq, Debug)]
struct Item {
    id: u32,
}

#[component]
fn RnHome() -> Widget {
    let navigation = use_navigation();
    rsx! {
        <View>
            <Text>"rn home"</Text>
            <Button label="details" on_press={move |_| navigation.navigate("Details", Item { id: 4 })} />
        </View>
    }
}

#[component]
fn RnDetails() -> Widget {
    let navigation = use_navigation();
    let item = use_route_params::<Item>();
    rsx! {
        <View>
            <Text>"rn details {item.map_or(0, |i| i.id)}"</Text>
            <Button label="more" on_press={move |_| navigation.push("Details", Item { id: 5 })} />
            <Button label="to home" on_press={move |_| navigation.navigate("Home", ())} />
        </View>
    }
}

#[component]
fn RnApp() -> Widget {
    rsx! {
        <NavigationContainer>
            <StackNavigator initial_route="Home">
                <StackScreen name="Home" component={RnHome::new} />
                <StackScreen
                    name="Details"
                    component={RnDetails::new}
                    options={ScreenOptions::new().title("Item")}
                />
            </StackNavigator>
        </NavigationContainer>
    }
}

#[test]
fn react_native_style_navigation() {
    let mut app = TestApp::new(RnApp::new());
    assert!(
        app.shape().contains("Screen \"Home\" header"),
        "{}",
        app.shape()
    );
    app.press_button("details");
    assert!(
        app.shape().contains("Screen \"Item\" header"),
        "{}",
        app.shape()
    );
    assert!(app.shape().contains("rn details 4"), "{}", app.shape());
    app.press_button("more");
    assert!(app.shape().contains("rn details 5"), "{}", app.shape());
    // navigate() goes back to a screen already on the stack.
    app.press_button("to home");
    assert!(app.shape().contains("rn home"), "{}", app.shape());
    assert!(!app.back());
}

#[component]
fn RnTabs() -> Widget {
    rsx! {
        <TabNavigator>
            <TabScreen name="Feed" component={|| rsx! { <Text>"the feed"</Text> }} />
            <TabScreen name="Me" component={|| rsx! { <Text>"me"</Text> }} options={ScreenOptions::new().title("Profile")} />
        </TabNavigator>
    }
}

#[test]
fn react_native_style_tabs() {
    let mut app = TestApp::new(RnTabs::new());
    assert!(app.shape().contains("Screen \"Feed\"\n"), "{}", app.shape());
    assert!(
        app.shape().contains("Screen \"Profile\" hidden"),
        "{}",
        app.shape()
    );
    app.select_tab(0, 1);
    assert!(app.shape().contains("me"), "{}", app.shape());
}

#[test]
fn a_window_of_another_size_lays_screens_out_again() {
    let app = TestApp::with_window(Notes::new(), Size::new(400.0, 800.0));
    let screen = app.nth(NodeKind::Screen, 0);
    assert_eq!(app.frame(screen).width, 400.0);
}
