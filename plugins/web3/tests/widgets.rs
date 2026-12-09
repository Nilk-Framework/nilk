//! ConnectButton, AccountChip and NetworkSwitcher on the mock backend
//! (#74), in each syntax and variant (#77).

use nilk::EventKind;
use nilk::prelude::*;
use nilk_test::TestApp;
use nilk_web3::mock::MockWallet;
use nilk_web3::{
    AccountChip, ChainId, ConnectButton, ConnectRequest, NetworkSwitcher, Wallet, Web3Theme,
    Web3Variant, provide_wallet, provide_web3_theme,
};

/// Runs `future` in a task of a test app and returns its output.
fn run<T: Send + 'static>(future: impl std::future::Future<Output = T> + Send + 'static) -> T {
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let o = out.clone();
    let future = std::cell::Cell::new(Some(future));
    let mut app = TestApp::with(move || {
        let o = o.clone();
        if let Some(f) = future.take() {
            use_hook(move || spawn_then(f, move |v| *o.borrow_mut() = Some(v)));
        }
        Text::new("x").into()
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("the task finished")
}

fn wallet() -> (MockWallet, Wallet) {
    let mock = MockWallet::new();
    mock.chains([ChainId::ETHEREUM, ChainId::evm(137)]);
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    (mock, wallet)
}

fn connected() -> (MockWallet, Wallet) {
    let (mock, wallet) = wallet();
    let request = ConnectRequest::new([ChainId::ETHEREUM]).optional([ChainId::evm(137)]);
    run(wallet.connect("mock", request)).unwrap();
    (mock, wallet)
}

/// Taps the pill showing `text`.
fn tap_text(app: &mut TestApp, text: &str) {
    let mut node = app.text_node(text);
    while !app.backend.listens(node, EventKind::Tap) {
        node = app
            .backend
            .parent(node)
            .unwrap_or_else(|| panic!("{text:?} is not tappable\n{}", app.tree()));
    }
    app.tap(node, 1.0, 1.0);
}

#[test]
fn connect_button_connects_and_disconnects_builder() {
    let (_, wallet) = wallet();
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        ConnectButton::new()
            .connector("mock")
            .chains(vec![ChainId::ETHEREUM])
            .into()
    });
    assert!(app.tree().contains("Connect wallet"), "{}", app.tree());
    tap_text(&mut app, "Connect wallet");
    app.settle();
    assert!(app.tree().contains("0x5aAe…eAed"), "{}", app.tree());
    tap_text(&mut app, "0x5aAe…eAed");
    app.settle();
    assert!(app.tree().contains("Connect wallet"), "{}", app.tree());
}

#[component]
fn UiBar(wallet: Wallet) -> Widget {
    provide_wallet(wallet);
    ui! {
        Column(children: [
            ConnectButton(connector: "mock", label: "Sign in", variant: Web3Variant::Outlined),
            AccountChip(variant: Web3Variant::Compact),
        ])
    }
}

#[test]
fn ui_button_and_chip() {
    let (_, wallet) = wallet();
    let mut app = TestApp::new(UiBar::new().wallet(wallet));
    // No chip while disconnected.
    assert!(!app.tree().contains("Ethereum"), "{}", app.tree());
    tap_text(&mut app, "Sign in");
    app.settle();
    assert!(
        app.tree().contains("0x5aAe…eAed · Ethereum"),
        "{}",
        app.tree()
    );
}

#[component]
fn RsxNetworks(wallet: Wallet) -> Widget {
    provide_wallet(wallet);
    rsx! {
        <View>
            <AccountChip />
            <NetworkSwitcher chains={vec![ChainId::ETHEREUM, ChainId::evm(137)]} />
        </View>
    }
}

#[test]
fn rsx_network_switcher_switches() {
    let (_, wallet) = connected();
    let mut app = TestApp::new(RsxNetworks::new().wallet(wallet.clone()));
    assert!(app.tree().contains("Polygon"), "{}", app.tree());
    tap_text(&mut app, "Polygon");
    app.settle();
    assert_eq!(wallet.chain(), Some(ChainId::evm(137)));
    // The current network can't be tapped.
    let ethereum = app.text_node("Ethereum");
    let parent = app.backend.parent(ethereum).unwrap();
    assert!(!app.backend.listens(parent, EventKind::Tap));
}

#[test]
fn the_switcher_is_empty_while_disconnected() {
    let (_, wallet) = wallet();
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        Column::new()
            .children(widgets![Text::new("top"), NetworkSwitcher::new()])
            .into()
    });
    app.settle();
    assert!(!app.tree().contains("Ethereum"), "{}", app.tree());
}

#[test]
fn every_variant_and_theme_renders() {
    for theme in [
        Web3Theme::light(),
        Web3Theme::dark().accent(nilk::Color::hex("#10B981")),
    ] {
        for variant in [
            Web3Variant::Filled,
            Web3Variant::Outlined,
            Web3Variant::Compact,
        ] {
            let (_, wallet) = connected();
            let mut app = TestApp::with(move || {
                provide_wallet(wallet.clone());
                provide_web3_theme(theme);
                Column::new()
                    .children(widgets![
                        ConnectButton::new().connector("mock").variant(variant),
                        AccountChip::new().variant(variant),
                        NetworkSwitcher::new().variant(variant),
                    ])
                    .into()
            });
            app.settle();
            assert!(
                app.tree().contains("0x5aAe…eAed · Ethereum"),
                "{variant:?}\n{}",
                app.tree()
            );
        }
    }
}
