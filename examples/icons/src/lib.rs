//! Icon packs demo: a tab bar using `Icon` with Lucide icons, and a grid of
//! icons demonstrating tinting and sizing.

use nilk::prelude::*;

pub fn init_icons() {
    nilk_icons_lucide::init();
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Home,
    Search,
    Settings,
}

const ACTIVE: Color = Color(0xFF_0066CC);
const INACTIVE: Color = Color(0xFF_888888);
const INK: Color = Color(0xFF_1A1A1A);
const RED: Color = Color(0xFF_CC0000);
const GOLD: Color = Color(0xFF_FFAA00);
const PURPLE: Color = Color(0xFF_7700CC);

#[component]
pub fn App() -> Widget {
    init_icons();
    let tab = use_signal(|| Tab::Home);

    ui! {
        SafeArea(child: Column(children: [
            if tab() == Tab::Home     { HomeTab() },
            if tab() == Tab::Search   { SearchTab() },
            if tab() == Tab::Settings { SettingsTab() },
            Row(children: [
                TabButton(icon: "home",     label: "Home",     active: tab() == Tab::Home,
                          on_tap: move |_| tab.set(Tab::Home)),
                TabButton(icon: "search",   label: "Search",   active: tab() == Tab::Search,
                          on_tap: move |_| tab.set(Tab::Search)),
                TabButton(icon: "settings", label: "Settings", active: tab() == Tab::Settings,
                          on_tap: move |_| tab.set(Tab::Settings)),
            ]),
        ]))
    }
}

#[component]
fn TabButton(icon: String, label: String, active: bool, on_tap: EventHandler<TapEvent>) -> Widget {
    let color = if active { ACTIVE } else { INACTIVE };
    ui! {
        GestureDetector(on_tap: on_tap, child:
            Column(children: [
                Icon(name: icon, size: 24, color: color),
                Text(label),
            ])
        )
    }
}

#[component]
fn HomeTab() -> Widget {
    ui! {
        Column(children: [
            Text("Home"),
            Row(children: [
                Icon(name: "bell",  size: 32, color: INK),
                Icon(name: "heart", size: 32, color: RED),
                Icon(name: "star",  size: 32, color: GOLD),
                Icon(name: "zap",   size: 32, color: PURPLE),
                Icon(name: "user",  size: 32, color: ACTIVE),
            ]),
        ])
    }
}

#[component]
fn SearchTab() -> Widget {
    ui! {
        Column(children: [
            Text("Search"),
            Icon(name: "search", size: 48, color: INK),
        ])
    }
}

#[component]
fn SettingsTab() -> Widget {
    ui! {
        Column(children: [
            Text("Settings"),
            Row(children: [
                Icon(name: "lock", size: 24, color: INK),
                Text("Privacy"),
            ]),
            Row(children: [
                Icon(name: "bell", size: 24, color: INK),
                Text("Notifications"),
            ]),
        ])
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);

#[cfg(test)]
mod tests {
    use nilk_test::TestApp;

    use super::*;

    #[test]
    fn app_renders_without_panic() {
        TestApp::new(App::new());
    }

    #[test]
    fn lucide_home_resolves() {
        assert!(nilk_icons_lucide::icon_path("home").is_some());
    }

    #[test]
    fn lucide_unknown_is_none() {
        assert!(nilk_icons_lucide::icon_path("not-an-icon").is_none());
    }
}
