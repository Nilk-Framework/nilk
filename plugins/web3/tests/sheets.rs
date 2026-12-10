//! WalletSheet (#75) and TxConfirmSheet (#76) on the mock backend, in
//! each syntax.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nilk::EventKind;
use nilk::prelude::*;
use nilk_test::TestApp;
use nilk_web3::mock::MockWallet;
use nilk_web3::{
    Amount, ChainId, Checks, Simulation, TxAction, TxConfirmSheet, TxSummary, Wallet, WalletOption,
    WalletSheet, provide_wallet,
};

/// Taps the widget showing `text` (its nearest tappable ancestor).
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

fn tappable(app: &TestApp, text: &str) -> bool {
    let mut node = app.text_node(text);
    loop {
        if app.backend.listens(node, EventKind::Tap) {
            return true;
        }
        match app.backend.parent(node) {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

fn mock_wallet() -> (MockWallet, Wallet) {
    let mock = MockWallet::new();
    mock.chains([ChainId::ETHEREUM]);
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    (mock, wallet)
}

fn options() -> Vec<WalletOption> {
    vec![
        WalletOption::new("rainbow", "Rainbow").connector("mock"),
        WalletOption::new("metamask", "MetaMask")
            .connector("mock")
            .installed(true),
    ]
}

#[test]
fn wallet_sheet_lists_installed_first_and_connects() {
    let (_, wallet) = mock_wallet();
    let picked = Rc::new(RefCell::new(None::<String>));
    let closed = Rc::new(Cell::new(false));
    let w = wallet.clone();
    let (p, c) = (picked.clone(), closed.clone());
    let mut app = TestApp::with(move || {
        provide_wallet(w.clone());
        let (p, c) = (p.clone(), c.clone());
        WalletSheet::new()
            .wallets(options())
            .chains(vec![ChainId::ETHEREUM])
            .on_select(move |o: WalletOption| *p.borrow_mut() = Some(o.id))
            .on_close(move |_| c.set(true))
            .into()
    });
    let tree = app.tree();
    let metamask = tree.find("MetaMask").unwrap();
    let rainbow = tree.find("Rainbow").unwrap();
    assert!(metamask < rainbow, "installed first:\n{tree}");
    assert!(tree.contains("Installed"), "{tree}");

    tap_text(&mut app, "MetaMask");
    app.settle();
    assert_eq!(picked.borrow().as_deref(), Some("metamask"));
    assert!(wallet.session().is_some());
    assert!(closed.get(), "closes once connected");
}

#[test]
fn wallet_sheet_shows_loading_and_empty_states() {
    let app = TestApp::with(|| {
        WalletSheet::new()
            .loading(true)
            .on_select(|_| {})
            .on_close(|_| {})
            .into()
    });
    assert!(app.tree().contains("Looking for wallets"), "{}", app.tree());
    drop(app);
    let mut app = TestApp::with(|| WalletSheet::new().on_select(|_| {}).on_close(|_| {}).into());
    app.settle();
    assert!(app.tree().contains("No wallet found"), "{}", app.tree());
}

#[component]
fn UiWalletSheet(wallet: Wallet) -> Widget {
    provide_wallet(wallet);
    ui! {
        WalletSheet(
            wallets: options(),
            title: "Pick a wallet",
            on_select: |_| {},
            on_close: |_| {},
        )
    }
}

#[component]
fn RsxWalletSheet(wallet: Wallet) -> Widget {
    provide_wallet(wallet);
    rsx! {
        <WalletSheet wallets={options()} title="Pick a wallet"
            on_select={|_| {}} on_close={|_| {}} />
    }
}

#[test]
fn wallet_sheet_in_ui_and_rsx() {
    let (_, wallet) = mock_wallet();
    let app = TestApp::new(UiWalletSheet::new().wallet(wallet.clone()));
    assert!(app.tree().contains("Pick a wallet"), "{}", app.tree());
    drop(app);
    let app = TestApp::new(RsxWalletSheet::new().wallet(wallet));
    assert!(app.tree().contains("Pick a wallet"), "{}", app.tree());
}

fn transfer() -> TxSummary {
    let mut summary = TxSummary::new(ChainId::ETHEREUM);
    summary.actions.push(TxAction::Transfer {
        from: None,
        to: "0x1111111111111111111111111111111111111111".into(),
        amount: Amount::native(1_500_000_000_000_000_000u128, 18, "ETH"),
    });
    summary.simulated(Simulation::success(Some(21_000)))
}

fn unlimited_approval() -> TxSummary {
    let mut summary = TxSummary::new(ChainId::ETHEREUM);
    summary.actions.push(TxAction::Approve {
        token: "0x2222222222222222222222222222222222222222".into(),
        spender: "0x3333333333333333333333333333333333333333".into(),
        amount: None,
    });
    summary.check(&Checks::default())
}

fn sheet(summary: TxSummary) -> (TestApp, Rc<Cell<u32>>, Rc<Cell<u32>>) {
    let approved = Rc::new(Cell::new(0));
    let rejected = Rc::new(Cell::new(0));
    let (a, r) = (approved.clone(), rejected.clone());
    let app = TestApp::with(move || {
        let (a, r) = (a.clone(), r.clone());
        TxConfirmSheet::new()
            .summary(summary.clone())
            .on_approve(move |_| a.set(a.get() + 1))
            .on_reject(move |_| r.set(r.get() + 1))
            .into()
    });
    (app, approved, rejected)
}

#[test]
fn confirm_sheet_approves() {
    let (mut app, approved, rejected) = sheet(transfer());
    let tree = app.tree();
    assert!(tree.contains("Send 1.5 ETH to 0x1111…1111"), "{tree}");
    assert!(tree.contains("should go through"), "{tree}");
    tap_text(&mut app, "Approve");
    assert_eq!((approved.get(), rejected.get()), (1, 0));
}

#[test]
fn confirm_sheet_rejects() {
    let (mut app, approved, rejected) = sheet(transfer());
    tap_text(&mut app, "Reject");
    assert_eq!((approved.get(), rejected.get()), (0, 1));
}

#[test]
fn confirm_sheet_shows_warnings_and_gates_approve() {
    let (mut app, approved, _) = sheet(unlimited_approval());
    let tree = app.tree();
    assert!(tree.contains("could spend all"), "{tree}");
    assert!(!tappable(&app, "Approve"), "approve waits for the tick");
    tap_text(&mut app, "☐ I understand the risks");
    app.settle();
    assert!(tappable(&app, "Approve"));
    tap_text(&mut app, "Approve");
    assert_eq!(approved.get(), 1);
}

#[component]
fn UiConfirm(summary: TxSummary) -> Widget {
    ui! {
        TxConfirmSheet(summary: summary, on_approve: |_| {}, on_reject: |_| {})
    }
}

#[component]
fn RsxConfirm(summary: TxSummary) -> Widget {
    rsx! {
        <TxConfirmSheet summary={summary} on_approve={|_| {}} on_reject={|_| {}} />
    }
}

#[test]
fn confirm_sheet_in_ui_and_rsx() {
    let app = TestApp::new(UiConfirm::new().summary(transfer()));
    assert!(app.tree().contains("Confirm transaction"), "{}", app.tree());
    drop(app);
    let app = TestApp::new(RsxConfirm::new().summary(transfer()));
    assert!(app.tree().contains("Confirm transaction"), "{}", app.tree());
}
