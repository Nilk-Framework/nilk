//! nilk-network against a mock native side.

use nilk::prelude::*;
use nilk_network::{Connection, NetworkStatus, use_network};
use nilk_test::{MockPlatform, TestApp};

const OFFLINE: NetworkStatus = NetworkStatus {
    online: false,
    connection: Connection::None,
    metered: false,
};
const CELLULAR: NetworkStatus = NetworkStatus {
    online: true,
    connection: Connection::Cellular,
    metered: true,
};

fn show() -> Widget {
    let s = use_network();
    Text::new(format!("{} {:?} {}", s.online, s.connection, s.metered)).into()
}

#[test]
fn unknown_and_online_without_a_native_side() {
    let mut app = TestApp::with(show);
    app.settle();
    assert!(app.tree().contains("true Unknown false"), "{}", app.tree());
}

#[test]
fn starts_from_the_status_now_and_follows_changes() {
    let native = MockPlatform::install();
    native.on("nilk.network", "get", |()| Ok(CELLULAR));
    let mut app = TestApp::with(show);
    assert!(native.listening("nilk.network", "change"));
    app.settle();
    assert!(app.tree().contains("true Cellular true"), "{}", app.tree());

    native.emit("nilk.network", "change", &OFFLINE);
    app.settle();
    assert!(app.tree().contains("false None false"), "{}", app.tree());

    drop(app);
    assert!(!native.listening("nilk.network", "change"));
}

#[test]
fn a_change_wins_over_an_older_answer() {
    let native = MockPlatform::install();
    let gets = native.hold("nilk.network", "get");
    let mut app = TestApp::with(show);
    app.flush();
    // The device goes offline while the first answer is on its way.
    native.emit("nilk.network", "change", &OFFLINE);
    app.flush();
    gets.next().reply(Ok(CELLULAR));
    app.settle();
    assert!(app.tree().contains("false None false"), "{}", app.tree());
}

#[test]
fn listeners_share_one_native_watch() {
    let native = MockPlatform::install();
    native.on("nilk.network", "get", |()| Ok(OFFLINE));
    let shown = Signal::new(true);
    let mut app = TestApp::with(move || {
        if shown.get() {
            ui! { Column(children: [Banner(), Banner()]) }
        } else {
            ui! { Column(children: [Banner()]) }
        }
    });
    app.settle();
    assert_eq!(app.tree().matches("offline").count(), 2, "{}", app.tree());

    shown.set(false);
    app.settle();
    assert!(native.listening("nilk.network", "change"));
    native.emit("nilk.network", "change", &CELLULAR);
    app.settle();
    assert_eq!(app.tree().matches("online").count(), 1, "{}", app.tree());

    drop(app);
    assert!(!native.listening("nilk.network", "change"));
}

#[component]
fn Banner() -> Widget {
    let text = if nilk_network::use_online() {
        "online"
    } else {
        "offline"
    };
    ui! { Text(text) }
}
