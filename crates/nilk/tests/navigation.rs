//! Stack navigation, context and the back button, on the mock backend.

use nilk::prelude::*;
use nilk_test::TestApp;

#[derive(Clone, PartialEq, Debug)]
enum Route {
    Home,
    Details(u32),
}

#[component]
fn Home() -> Widget {
    let nav = use_navigator::<Route>();
    let mut taps = use_signal(|| 0);
    ui! {
        Column(children: [
            Text("Home, {taps} taps"),
            Button(label: "tap", on_pressed: move |_| taps += 1),
            Button(label: "open 7", on_pressed: move |_| nav.push(Route::Details(7))),
        ])
    }
}

#[component]
fn Details(id: u32) -> Widget {
    let nav = use_navigator::<Route>();
    let mut likes = use_signal(|| 0);
    ui! {
        Column(children: [
            Text("Details {id}, {likes} likes"),
            Button(label: "like {id}", on_pressed: move |_| likes += 1),
            Button(label: "next", on_pressed: move |_| nav.push(Route::Details(id + 1))),
            Button(label: "back", on_pressed: move |_| { nav.pop(); }),
            Button(label: "home", on_pressed: move |_| nav.pop_to_root()),
            Button(label: "swap", on_pressed: move |_| nav.replace(Route::Details(100))),
        ])
    }
}

#[component]
fn App() -> Widget {
    ui! {
        Navigator(initial: Route::Home, builder: |route: &Route| match route {
            Route::Home => ui! { Home() },
            Route::Details(id) => ui! { Details(id: *id) },
        })
    }
}

#[test]
fn push_and_pop_keep_the_screens_below() {
    let mut app = TestApp::new(App::new());
    app.press_button("tap");
    app.press_button("tap");
    app.press_button("open 7");
    let tree = app.tree();
    assert!(tree.contains("Details 7, 0 likes"), "{tree}");
    // Home is still mounted, hidden: it can't be seen or tapped.
    assert!(!tree.contains("Home"), "{tree}");
    assert!(tree.contains("hidden"), "{tree}");

    app.press_button("like 7");
    app.press_button("next");
    assert!(app.tree().contains("Details 8, 0 likes"), "{}", app.tree());
    app.press_button("back");
    assert!(app.tree().contains("Details 7, 1 likes"), "{}", app.tree());
    app.press_button("back");
    assert!(app.tree().contains("Home, 2 taps"), "{}", app.tree());
}

#[test]
fn showing_a_screen_again_does_not_recreate_it() {
    let mut app = TestApp::new(App::new());
    app.press_button("open 7");
    app.log();
    app.press_button("back");
    let log = app.diff_log();
    assert!(
        log.iter().all(|l| !l.starts_with("create")),
        "Home is shown again, not rebuilt: {log:?}"
    );
}

#[test]
fn replace_and_pop_to_root() {
    let mut app = TestApp::new(App::new());
    app.press_button("open 7");
    app.press_button("next");
    app.press_button("swap");
    assert!(app.tree().contains("Details 100"), "{}", app.tree());
    app.press_button("back");
    assert!(app.tree().contains("Details 7"), "{}", app.tree());
    app.press_button("next");
    app.press_button("home");
    assert!(app.tree().contains("Home"), "{}", app.tree());
    // The root can't be popped.
    assert!(!app.back());
}

#[test]
fn the_back_button_pops() {
    let mut app = TestApp::new(App::new());
    app.press_button("open 7");
    app.press_button("next");
    assert!(app.back());
    assert!(app.tree().contains("Details 7"), "{}", app.tree());
    assert!(app.back());
    assert!(app.tree().contains("Home"), "{}", app.tree());
    // Nothing left to pop: the platform leaves the app.
    assert!(!app.back());
}

#[component]
fn Form() -> Widget {
    let nav = use_navigator::<Route>();
    let dirty = use_signal(|| true);
    let mut asked = use_signal(|| 0);
    use_back_handler(move || {
        if dirty() {
            asked += 1;
            true
        } else {
            false
        }
    });
    let _ = nav;
    ui! {
        Column(children: [
            Text("Form, asked {asked}"),
            Button(label: "save", on_pressed: move |_| dirty.set(false)),
        ])
    }
}

#[component]
fn FormApp() -> Widget {
    ui! {
        Navigator(initial: Route::Home, builder: |route: &Route| match route {
            Route::Home => ui! { Home() },
            Route::Details(_) => ui! { Form() },
        })
    }
}

#[test]
fn a_screen_can_handle_back_first() {
    let mut app = TestApp::new(FormApp::new());
    app.press_button("open 7");
    assert!(app.back());
    assert!(app.tree().contains("Form, asked 1"), "{}", app.tree());
    app.press_button("save");
    assert!(app.back());
    assert!(app.tree().contains("Home"), "{}", app.tree());
}

#[derive(Clone, PartialEq, Debug)]
enum Tab {
    List,
    Item(u32),
}

#[component]
fn Inner() -> Widget {
    ui! {
        Navigator(initial: Tab::List, builder: |tab: &Tab| match tab {
            Tab::List => ui! { TabList() },
            Tab::Item(n) => ui! { Text("item {n}") },
        })
    }
}

#[component]
fn TabList() -> Widget {
    let tabs = use_navigator::<Tab>();
    let outer = use_navigator::<Route>();
    ui! {
        Column(children: [
            Button(label: "item 1", on_pressed: move |_| tabs.push(Tab::Item(1))),
            Button(label: "outer", on_pressed: move |_| outer.push(Route::Details(9))),
        ])
    }
}

#[component]
fn Nested() -> Widget {
    ui! {
        Navigator(initial: Route::Home, builder: |route: &Route| match route {
            Route::Home => ui! { Inner() },
            Route::Details(id) => ui! { Details(id: *id) },
        })
    }
}

#[test]
fn nested_navigators() {
    let mut app = TestApp::new(Nested::new());
    app.press_button("item 1");
    assert!(app.tree().contains("item 1"), "{}", app.tree());
    // Back pops the inner navigator first, then there is nothing to pop.
    assert!(app.back());
    assert!(app.tree().contains("outer"), "{}", app.tree());
    assert!(!app.back());
}

#[test]
fn a_hidden_inner_navigator_ignores_back() {
    let mut app = TestApp::new(Nested::new());
    app.press_button("item 1");
    app.back();
    app.press_button("outer");
    assert!(app.tree().contains("Details 9"), "{}", app.tree());
    app.press_button("next");
    assert!(app.back());
    assert!(app.tree().contains("Details 9"), "{}", app.tree());
    assert!(app.back());
    assert!(app.tree().contains("outer"), "{}", app.tree());
    assert!(!app.back());
}

#[derive(Clone)]
struct Theme(&'static str);

#[component]
fn Themed() -> Widget {
    let theme = use_context::<Theme>().map_or("none", |t| t.0);
    ui! { Text("theme {theme}") }
}

#[test]
fn context_reaches_components_below() {
    let app = TestApp::with(|| {
        provide_context(Theme("dark"));
        ui! { Column(children: [Themed()]) }
    });
    assert!(app.tree().contains("theme dark"), "{}", app.tree());
    drop(app);
    let app = TestApp::new(Themed::new());
    assert!(app.tree().contains("theme none"), "{}", app.tree());
}

#[test]
fn pushing_hides_the_screen_below() {
    let mut app = TestApp::new(App::new());
    app.log();
    app.press_button("open 7");
    let log = app.diff_log();
    // Home is untouched (not rendered again); the new screen is built next
    // to it, filling the window, then the navigator shows it on top.
    assert_eq!(log[..2], ["request_flush", "create #8 Screen"]);
    assert_eq!(log.last().unwrap(), "stack #2 [#3, #8] Push");
    assert!(
        log.iter()
            .all(|l| !l.contains("#3 ") && !l.contains("Home")),
        "{log:?}"
    );
    assert!(
        app.tree()
            .contains("  Screen [0,0 360x640]\n      Text \"Details 7"),
        "{}",
        app.tree()
    );
}

#[component]
fn RsxApp() -> Widget {
    rsx! {
        <Navigator
            initial={Route::Home}
            builder={|route: &Route| match route {
                Route::Home => rsx! { <Home /> },
                Route::Details(id) => rsx! { <Details id={*id} /> },
            }}
        />
    }
}

#[test]
fn rsx_navigator() {
    let mut app = TestApp::new(RsxApp::new());
    app.press_button("open 7");
    assert!(app.tree().contains("Details 7"), "{}", app.tree());
    assert!(app.back());
    assert!(app.tree().contains("Home"), "{}", app.tree());
}
