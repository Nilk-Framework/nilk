//! The wallet example on the mock backend, with a `MockWallet` as the
//! wallet app (#80, #81).

use nilk::EventKind;
use nilk::prelude::*;
use nilk_test::TestApp;
use nilk_web3::mock::MockWallet;
use nilk_web3::{AccountId, ChainId, SignRequest, Wallet, WalletOption, provide_wallet};
use nilk_web3_wallet::{App, prepare_send, testnets};

const ME: &str = "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed";
const YOU: &str = "0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359";

#[component]
fn Harness(wallet: Wallet) -> Widget {
    provide_wallet(wallet);
    App::new()
        .wallets(vec![
            WalletOption::new("mock", "Mock wallet")
                .connector("mock")
                .installed(true),
        ])
        .into()
}

fn mock() -> (MockWallet, Wallet) {
    let mock = MockWallet::new();
    mock.chains(testnets());
    mock.accounts_are([AccountId::new(ChainId::ETHEREUM_SEPOLIA, ME).unwrap()]);
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    (mock, wallet)
}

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

fn connected() -> (MockWallet, TestApp) {
    let (mock, wallet) = mock();
    let mut app = TestApp::new(Harness::new().wallet(wallet));
    app.press_button("Connect wallet");
    app.settle();
    tap_text(&mut app, "Mock wallet");
    app.settle();
    (mock, app)
}

#[test]
fn connects_through_the_wallet_sheet() {
    let (_, mut app) = connected();
    app.settle();
    let tree = app.tree();
    assert!(!tree.contains("Not connected"), "{tree}");
    assert!(tree.contains("Sepolia"), "{tree}");
}

#[test]
fn sends_after_the_confirm_sheet() {
    let (mock, mut app) = connected();
    app.press_button("Send");
    app.settle();
    let to = app.field(0);
    app.type_text(to, YOU);
    let amount = app.field(1);
    app.type_text(amount, "0.01");
    app.press_button("Review");
    app.settle();
    let tree = app.tree();
    assert!(tree.contains("Send 0.01 ETH to 0xfB69…d359"), "{tree}");
    tap_text(&mut app, "Approve");
    app.settle();
    assert!(app.tree().contains("Sent"), "{}", app.tree());
    let requests = mock.requests();
    assert!(
        matches!(
            requests.last(),
            Some(SignRequest::Transaction { send: true, .. })
        ),
        "{requests:?}"
    );
}

#[test]
fn rejecting_sends_nothing() {
    let (mock, mut app) = connected();
    app.press_button("Send");
    app.settle();
    let to = app.field(0);
    app.type_text(to, YOU);
    let amount = app.field(1);
    app.type_text(amount, "1");
    app.press_button("Review");
    app.settle();
    tap_text(&mut app, "Reject");
    app.settle();
    assert!(mock.requests().is_empty());
}

#[test]
fn settings_disconnects() {
    let (_, mut app) = connected();
    app.press_button("Settings");
    app.settle();
    app.press_button("Disconnect");
    app.settle();
    assert!(app.tree().contains("Not connected"), "{}", app.tree());
}

#[test]
fn settings_toggles_a_chain() {
    let (_, mut app) = connected();
    app.press_button("Settings");
    app.settle();
    app.press_button("☑ Solana Devnet");
    app.settle();
    assert!(app.tree().contains("☐ Solana Devnet"), "{}", app.tree());
}

#[test]
fn network_screen_lists_the_session_chains() {
    let (_, mut app) = connected();
    app.press_button("Network");
    app.settle();
    let tree = app.tree();
    assert!(tree.contains("Stellar Testnet"), "{tree}");
}

#[test]
fn prepare_send_checks_its_input() {
    let from = AccountId::new(ChainId::ETHEREUM_SEPOLIA, ME).unwrap();
    assert!(prepare_send(&from, "nope", "1", vec![]).is_err());
    assert!(prepare_send(&from, YOU, "lots", vec![]).is_err());
    let (summary, _) = prepare_send(&from, YOU, "1.5", vec![ChainId::ETHEREUM]).unwrap();
    // Sepolia isn't a chain of that session: a warning.
    assert!(summary.is_dangerous());
}
