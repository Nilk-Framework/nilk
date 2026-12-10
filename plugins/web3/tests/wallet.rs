//! The wallet, its hooks and MockWallet, on the mock backend (#37, #38,
//! #39).

use std::time::{SystemTime, UNIX_EPOCH};

use nilk::prelude::*;
use nilk_test::TestApp;
use nilk_web3::mock::{MockWallet, Reply};
use nilk_web3::{
    AccountId, ChainId, ConnectRequest, SignRequest, SignResponse, SignStatus, Status,
    TransactionPayload, Wallet, Web3Error, provide_wallet, use_chain, use_send_transaction,
    use_sign_message, use_wallet,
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
        ui! { Text("x") }
    });
    app.settle();
    drop(app);
    out.borrow_mut().take().expect("the task finished")
}

fn wallet_with(mock: &MockWallet) -> Wallet {
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    wallet
}

fn ethereum() -> ConnectRequest {
    ConnectRequest::new([ChainId::ETHEREUM])
}

fn account(text: &str) -> AccountId {
    text.parse().unwrap()
}

// ---------------------------------------------------------------------------
// Wallet and MockWallet (#37)

#[test]
fn connects_and_disconnects_through_the_mock() {
    let mock = MockWallet::new();
    let wallet = wallet_with(&mock);
    assert_eq!(wallet.status(), Status::Disconnected);

    let session = run(wallet.connect("mock", ethereum())).unwrap();
    assert_eq!(wallet.status(), Status::Connected);
    assert_eq!(session.accounts, mock.accounts());
    assert_eq!(wallet.chain(), Some(ChainId::ETHEREUM));
    assert_eq!(wallet.session(), Some(session));

    run(wallet.disconnect()).unwrap();
    assert_eq!(wallet.status(), Status::Disconnected);
    assert_eq!(wallet.session(), None);
    assert_eq!(mock.disconnects(), 1);
    assert_eq!(mock.session(), None);
}

#[test]
fn disconnecting_ends_the_session_here_before_the_future_runs() {
    // A screen that disconnects and closes at once cancels the task the
    // future runs in, maybe before it starts.
    let mock = MockWallet::new();
    let wallet = wallet_with(&mock);
    run(wallet.connect("mock", ethereum())).unwrap();
    drop(wallet.disconnect());
    assert_eq!(wallet.status(), Status::Disconnected);
    assert_eq!(wallet.session(), None);
    // The wallet itself is told only by the future.
    assert_eq!(mock.disconnects(), 0);
}

#[test]
fn a_rejected_connect_leaves_the_wallet_disconnected() {
    let mock = MockWallet::new();
    mock.connect_reply(Reply::Reject);
    let wallet = wallet_with(&mock);
    let err = run(wallet.connect("mock", ethereum())).unwrap_err();
    assert_eq!(err, Web3Error::UserRejected);
    assert_eq!(wallet.status(), Status::Disconnected);
}

#[test]
fn an_unsupported_chain_or_connector_fails() {
    let mock = MockWallet::new();
    let wallet = wallet_with(&mock);
    let err = run(wallet.connect("mock", ConnectRequest::new([ChainId::SOLANA]))).unwrap_err();
    assert_eq!(err, Web3Error::UnsupportedChain(ChainId::SOLANA));
    let err = run(wallet.connect("nope", ethereum())).unwrap_err();
    assert_eq!(err.code(), Web3Error::OTHER);
}

#[test]
fn the_wallet_follows_changes_made_in_the_wallet_app() {
    let mock = MockWallet::new();
    mock.chains([ChainId::ETHEREUM, ChainId::evm(137)]);
    let wallet = wallet_with(&mock);
    run(wallet.connect("mock", ethereum().optional([ChainId::evm(137)]))).unwrap();

    let other = account("eip155:1:0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359");
    mock.change_accounts([other.clone()]);
    run(tokio_yield());
    assert_eq!(wallet.accounts(), [other]);

    mock.change_chain(ChainId::evm(137));
    run(tokio_yield());
    assert_eq!(wallet.chain(), Some(ChainId::evm(137)));

    mock.end_session(Some("user disconnected in the wallet"));
    run(tokio_yield());
    assert_eq!(wallet.status(), Status::Disconnected);
    assert_eq!(wallet.session(), None);
}

/// Lets the wallet's forwarding task catch up.
async fn tokio_yield() {
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
}

#[test]
fn an_expired_session_counts_as_none() {
    let mock = MockWallet::new();
    let past = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        - 1;
    mock.session_expiry(Some(past));
    let wallet = wallet_with(&mock);
    run(wallet.connect("mock", ethereum())).unwrap();
    assert_eq!(wallet.session(), None);
    assert!(wallet.account().is_none());
}

#[test]
fn switching_chains_goes_through_the_wallet() {
    let mock = MockWallet::new();
    mock.chains([ChainId::ETHEREUM, ChainId::evm(10)]);
    let wallet = wallet_with(&mock);
    run(wallet.connect("mock", ethereum())).unwrap();
    let session = run(wallet.switch_chain(ChainId::evm(10))).unwrap();
    assert_eq!(session.chain(), Some(&ChainId::evm(10)));
    assert_eq!(wallet.chain(), Some(ChainId::evm(10)));
    let err = run(wallet.switch_chain(ChainId::SOLANA)).unwrap_err();
    assert_eq!(err, Web3Error::UnsupportedChain(ChainId::SOLANA));
}

// ---------------------------------------------------------------------------
// use_wallet and use_chain (#38), in each syntax

#[test]
fn use_wallet_follows_each_state_change_builder() {
    let mock = MockWallet::new();
    mock.chains([ChainId::ETHEREUM, ChainId::evm(137)]);
    let wallet = wallet_with(&mock);
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        let wallet = use_wallet();
        let chain = use_chain();
        let status = format!("{:?}", wallet.status());
        let chain_text = chain.get().map_or("none".into(), |c| c.to_string());
        Column::new()
            .children(widgets![
                Text::new(format!("status {status}")),
                Text::new(format!("chain {chain_text}")),
                Text::new(format!("accounts {}", wallet.accounts().len())),
                Button::new().label("connect").on_pressed(move |_| {
                    wallet.connect(
                        "mock",
                        ConnectRequest::new([ChainId::ETHEREUM]).optional([ChainId::evm(137)]),
                    );
                }),
                Button::new().label("polygon").on_pressed(move |_| {
                    chain.switch_chain(ChainId::evm(137));
                }),
                Button::new().label("disconnect").on_pressed(move |_| {
                    wallet.disconnect();
                }),
            ])
            .into()
    });
    assert!(app.tree().contains("status Disconnected"), "{}", app.tree());

    app.press_button("connect");
    app.settle();
    assert!(app.tree().contains("status Connected"), "{}", app.tree());
    assert!(app.tree().contains("chain eip155:1"), "{}", app.tree());
    assert!(app.tree().contains("accounts 1"), "{}", app.tree());

    app.press_button("polygon");
    app.settle();
    assert!(app.tree().contains("chain eip155:137"), "{}", app.tree());

    // A change made in the wallet app.
    mock.change_accounts([]);
    wait_for(&mut app, "accounts 0");

    app.press_button("disconnect");
    app.settle();
    assert!(app.tree().contains("status Disconnected"), "{}", app.tree());
}

/// Settles until `text` shows, for changes that come from another thread.
fn wait_for(app: &mut TestApp, text: &str) {
    for _ in 0..50 {
        app.settle();
        if app.tree().contains(text) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{text:?} never showed\n{}", app.tree());
}

#[component]
fn UiAccount(wallet: Wallet) -> Widget {
    provide_wallet(wallet);
    let wallet = use_wallet();
    let label = match wallet.account() {
        Some(account) => format!(
            "account {}",
            nilk_web3::address::shorten(account.address(), 4)
        ),
        None => "no account".to_owned(),
    };
    ui! {
        Column(children: [
            Text(label),
            Button(label: "connect", on_pressed: move |_| {
                wallet.connect("mock", ConnectRequest::new([ChainId::ETHEREUM]));
            }),
        ])
    }
}

#[test]
fn use_wallet_in_ui() {
    let mock = MockWallet::new();
    let mut app = TestApp::new(UiAccount::new().wallet(wallet_with(&mock)));
    assert!(app.tree().contains("no account"), "{}", app.tree());
    app.press_button("connect");
    app.settle();
    assert!(app.tree().contains("account 0x5aAe…eAed"), "{}", app.tree());
}

#[component]
fn RsxStatus(wallet: Wallet) -> Widget {
    provide_wallet(wallet);
    let wallet = use_wallet();
    let status = format!("{:?}", wallet.status());
    rsx! {
        <View>
            <Text>"status {status}"</Text>
            <Button label="connect" on_pressed={move |_| { wallet.connect("mock", ConnectRequest::new([ChainId::ETHEREUM])); }} />
        </View>
    }
}

#[test]
fn use_wallet_in_rsx() {
    let mock = MockWallet::new();
    mock.connect_reply(Reply::Reject);
    let mut app = TestApp::new(RsxStatus::new().wallet(wallet_with(&mock)));
    app.press_button("connect");
    app.settle();
    // Rejected: back to Disconnected.
    assert!(app.tree().contains("status Disconnected"), "{}", app.tree());
    app.press_button("connect");
    app.settle();
    assert!(app.tree().contains("status Connected"), "{}", app.tree());
}

// ---------------------------------------------------------------------------
// Signing (#39)

/// An app with a connected wallet and buttons that sign and send.
fn signing_app(mock: &MockWallet) -> TestApp {
    let wallet = wallet_with(mock);
    run(wallet.connect("mock", ethereum())).unwrap();
    TestApp::with(move || {
        provide_wallet(wallet.clone());
        let sign = use_sign_message();
        let send = use_send_transaction();
        let text = match (sign.status(), send.status()) {
            (SignStatus::Done(sig), _) => format!("signed {}", sig.len()),
            (SignStatus::Failed(e), _) | (_, SignStatus::Failed(e)) => {
                format!("failed {}", e.code())
            }
            (_, SignStatus::Done(hash)) => format!("sent {}", &hash[..4]),
            (SignStatus::AwaitingWallet, _) | (_, SignStatus::AwaitingWallet) => "waiting".into(),
            _ => "idle".into(),
        };
        Column::new()
            .children(widgets![
                Text::new(text),
                Button::new()
                    .label("sign")
                    .on_pressed(move |_| sign.sign("Sign in to Example")),
                Button::new().label("send").on_pressed(move |_| {
                    send.send(TransactionPayload::Json(serde_json::json!({
                        "to": "0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359",
                        "value": "0x1",
                    })))
                }),
            ])
            .into()
    })
}

#[test]
fn an_approved_signature_comes_back() {
    let mock = MockWallet::new();
    let mut app = signing_app(&mock);
    app.press_button("sign");
    app.settle();
    assert!(app.tree().contains("signed 65"), "{}", app.tree());
    assert_eq!(
        mock.requests(),
        [SignRequest::message(
            mock.accounts()[0].clone(),
            "Sign in to Example"
        )]
    );
}

#[test]
fn a_rejected_signature_fails_with_user_rejected() {
    let mock = MockWallet::new();
    mock.reply_next(Reply::Reject);
    let mut app = signing_app(&mock);
    app.press_button("sign");
    app.settle();
    assert!(
        app.tree().contains("failed user_rejected"),
        "{}",
        app.tree()
    );
    assert_eq!(mock.requests().len(), 1);
}

#[test]
fn a_wallet_error_comes_back() {
    let mock = MockWallet::new();
    mock.reply_next(Reply::Fail(Web3Error::Timeout));
    let mut app = signing_app(&mock);
    app.press_button("send");
    app.settle();
    assert!(app.tree().contains("failed timeout"), "{}", app.tree());
}

#[test]
fn a_sent_transaction_gives_its_hash() {
    let mock = MockWallet::new();
    let mut app = signing_app(&mock);
    app.press_button("send");
    app.settle();
    assert!(app.tree().contains("sent 0x"), "{}", app.tree());
    assert!(matches!(
        mock.requests()[0],
        SignRequest::Transaction { send: true, .. }
    ));
}

#[test]
fn a_custom_response_is_checked_for_its_kind() {
    let mock = MockWallet::new();
    mock.reply_next(Reply::Respond(SignResponse::TransactionHash(
        "0xabc".into(),
    )));
    let mut app = signing_app(&mock);
    app.press_button("sign");
    app.settle();
    assert!(app.tree().contains("failed other"), "{}", app.tree());
}

#[test]
fn signing_outside_a_press_never_reaches_the_wallet() {
    let mock = MockWallet::new();
    let wallet = wallet_with(&mock);
    run(wallet.connect("mock", ethereum())).unwrap();
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        let sign = use_sign_message();
        // While rendering: not a user action.
        use_hook(|| sign.sign("sneaky"));
        // From a task's callback: not one either.
        use_hook(|| spawn_then(async {}, move |()| sign.sign("sneakier")));
        let text = match sign.status() {
            SignStatus::Failed(e) => format!("failed {}", e.code()),
            other => format!("{other:?}"),
        };
        Text::new(text).into()
    });
    app.settle();
    assert!(
        app.tree().contains("failed no_user_action"),
        "{}",
        app.tree()
    );
    assert!(mock.requests().is_empty());
}

#[test]
fn signing_without_a_session_fails_clearly() {
    let mock = MockWallet::new();
    let wallet = wallet_with(&mock);
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        let sign = use_sign_message();
        let text = match sign.status() {
            SignStatus::Failed(e) => format!("failed {}", e.code()),
            _ => "idle".into(),
        };
        Column::new()
            .children(widgets![
                Text::new(text),
                Button::new()
                    .label("sign")
                    .on_pressed(move |_| sign.sign("hi")),
            ])
            .into()
    });
    app.press_button("sign");
    app.settle();
    assert!(
        app.tree().contains("failed not_connected"),
        "{}",
        app.tree()
    );
    assert!(mock.requests().is_empty());
}
