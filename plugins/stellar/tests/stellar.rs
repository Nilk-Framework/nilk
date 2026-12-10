//! nilk-stellar against recorded Horizon answers (#60, #61). Quickstart
//! tests come with #78.

use nilk::prelude::*;
use nilk_stellar::{HorizonClient, PUBNET, StellarAsset, TESTNET, parse_amount};
use nilk_test::TestApp;
use nilk_web3::mock::MockWallet;
use nilk_web3::rpc::MockTransport;
use nilk_web3::{
    AccountId, Asset, ChainId, ConnectRequest, SignRequest, TransactionPayload, Wallet, Web3Error,
    use_balance,
};
use serde_json::json;

const G: &str = "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ";
const ISSUER: &str = "GA7QYNF7SOWQ3GLR2BGMZEHXAVIRZA4KVWLTJJFC7MGXUA74P7UJVSGZ";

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

fn account() -> AccountId {
    ChainId::STELLAR_TESTNET.account(G).unwrap()
}

/// A testnet Horizon with an account holding lumens and USDC.
fn horizon(passphrase: &str) -> MockTransport {
    nilk_stellar::set_horizon_url(ChainId::STELLAR_TESTNET, "http://horizon.test");
    let horizon = MockTransport::new();
    horizon
        .on_http("GET", "/", 200, json!({ "network_passphrase": passphrase }))
        .on_http("GET", "/fee_stats", 200, json!({ "last_ledger_base_fee": "100" }))
        .on_http(
            "GET",
            &format!("/accounts/{G}"),
            200,
            json!({
                "id": G,
                "sequence": "1000",
                "balances": [
                    { "balance": "100.5000000", "asset_type": "native" },
                    { "balance": "2.0000000", "limit": "1000.0000000", "asset_type": "credit_alphanum4",
                      "asset_code": "USDC", "asset_issuer": ISSUER },
                ],
            }),
        )
        .on_http("POST", "/transactions", 200, json!({ "hash": "abc123", "ledger": 7 }));
    horizon
}

fn client(horizon: &MockTransport) -> HorizonClient {
    HorizonClient::with_transport(
        ChainId::STELLAR_TESTNET,
        "http://horizon.test",
        horizon.clone().into_arc(),
    )
    .unwrap()
}

#[test]
fn reads_an_account() {
    let horizon = horizon(TESTNET);
    let c = client(&horizon);
    let found = run(async move { c.account(G).await }).unwrap().unwrap();
    assert_eq!(found.sequence, 1000);
    assert_eq!(found.balances[0].asset, None);
    assert_eq!(found.balances[0].amount, parse_amount("100.5").unwrap());
    assert_eq!(found.balances[1].asset, Some(format!("USDC:{ISSUER}")));
}

#[test]
fn a_missing_account_is_none() {
    let horizon = horizon(TESTNET);
    horizon.on_http("GET", "/accounts/GBMISSING", 404, json!({ "status": 404 }));
    let c = client(&horizon);
    assert_eq!(
        run(async move { c.account("GBMISSING").await }).unwrap(),
        None
    );
}

#[test]
fn use_balance_reads_lumens_and_assets() {
    let horizon = horizon(TESTNET);
    nilk_stellar::register_with_transport(horizon.into_arc());
    let mut app = TestApp::with(move || {
        let xlm = use_balance(Some(account()), Asset::Native);
        let usdc = use_balance(Some(account()), Asset::Token(format!("USDC:{ISSUER}")));
        let show = |b: Option<nilk_web3::Balance>| b.map_or("-".into(), |b| b.to_string());
        Text::new(format!("{} / {}", show(xlm.data()), show(usdc.data()))).into()
    });
    app.settle();
    assert!(app.tree().contains("100.5 XLM / 2 USDC"), "{}", app.tree());
}

#[test]
fn prepares_a_payment_with_the_next_sequence() {
    let horizon = horizon(TESTNET);
    let request = run(nilk_stellar::prepare_payment(
        client(&horizon),
        account(),
        G.into(),
        StellarAsset::Native,
        parse_amount("1").unwrap(),
    ))
    .unwrap();
    let SignRequest::Transaction {
        transaction: TransactionPayload::Bytes(envelope),
        send: false,
        ..
    } = request
    else {
        panic!("{request:?}");
    };
    // Envelope type 2, then the source, the fee (100) and the sequence
    // (1001).
    assert_eq!(&envelope[..4], [0, 0, 0, 2]);
    assert_eq!(&envelope[40..44], 100u32.to_be_bytes());
    assert_eq!(&envelope[44..52], 1001i64.to_be_bytes());
}

#[test]
fn refuses_a_horizon_on_another_network() {
    // The account is on testnet; this Horizon is on the public network.
    let horizon = horizon(PUBNET);
    let err = run(nilk_stellar::prepare_payment(
        client(&horizon),
        account(),
        G.into(),
        StellarAsset::Native,
        1,
    ))
    .unwrap_err();
    assert!(
        matches!(err, Web3Error::InvalidRequest(ref m) if m.contains("Public Global")),
        "{err}"
    );
}

#[test]
fn refuses_an_account_on_another_network() {
    let horizon = horizon(TESTNET);
    let pubnet_account = ChainId::STELLAR.account(G).unwrap();
    let err = run(nilk_stellar::prepare_change_trust(
        client(&horizon),
        pubnet_account,
        StellarAsset::parse(&format!("USDC:{ISSUER}")).unwrap(),
        i64::MAX,
    ))
    .unwrap_err();
    assert_eq!(err, Web3Error::UnsupportedChain(ChainId::STELLAR));
}

#[test]
fn a_press_signs_with_the_wallet_and_submits_to_horizon() {
    let horizon = horizon(TESTNET);
    let mock = MockWallet::new();
    mock.accounts_are([account()]);
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    run(wallet.connect("mock", ConnectRequest::new([ChainId::STELLAR_TESTNET]))).unwrap();
    let client = client(&horizon);
    let result = Signal::new(String::new());
    let mut app = TestApp::with(move || {
        let wallet = wallet.clone();
        let client = client.clone();
        Column::new()
            .children(widgets![
                Text::new(result.get()),
                Button::new().label("pay").on_pressed(move |_| {
                    let Some(action) = UserAction::current() else {
                        return;
                    };
                    let payment = nilk_stellar::prepare_payment(
                        client.clone(),
                        account(),
                        G.into(),
                        StellarAsset::Native,
                        1,
                    );
                    spawn_then(
                        nilk_stellar::sign_and_submit(&wallet, action, client.clone(), payment),
                        move |r| {
                            result.set(match r {
                                Ok(s) => format!("submitted {}", s.hash),
                                Err(e) => format!("failed {e}"),
                            })
                        },
                    );
                }),
            ])
            .into()
    });
    app.press_button("pay");
    app.settle();
    assert!(app.tree().contains("submitted abc123"), "{}", app.tree());
    assert_eq!(mock.requests().len(), 1);
    let posted = horizon
        .requests()
        .into_iter()
        .find(|r| r.method == "POST")
        .unwrap();
    assert!(
        String::from_utf8(posted.body.unwrap())
            .unwrap()
            .starts_with("tx=AAAAAg")
    );
}

#[test]
fn simulate_flags_a_payment_to_a_missing_account() {
    const MISSING: &str = "GDWUSKGGFDI4FRXK5EBTRECZSVQSSWJHHJOGH6JWG3AUMFFMQ435DIAG";
    let horizon = horizon(TESTNET);
    horizon.on_http(
        "GET",
        &format!("/accounts/{MISSING}"),
        404,
        json!({ "status": 404 }),
    );
    let c = client(&horizon);
    let payment = |sequence| {
        let tx = nilk_stellar::Transaction {
            source: G.into(),
            fee: 100,
            sequence,
            time_bounds: None,
            memo: None,
            operations: vec![nilk_stellar::Operation::Payment {
                destination: MISSING.into(),
                asset: StellarAsset::Native,
                amount: parse_amount("1").unwrap(),
            }],
        };
        TransactionPayload::Bytes(tx.to_envelope_xdr().unwrap())
    };

    let summary = nilk_stellar::summarize(&ChainId::STELLAR_TESTNET, &payment(1001)).unwrap();
    assert_eq!(summary.from.as_deref(), Some(G));

    let client = c.clone();
    let simulation =
        run(async move { nilk_stellar::simulate(&client, &payment(1001)).await }).unwrap();
    assert!(!simulation.success);
    assert!(simulation.error.unwrap().contains("create-account"));

    let simulation = run(async move { nilk_stellar::simulate(&c, &payment(1000)).await }).unwrap();
    assert!(simulation.error.unwrap().contains("stale"));
}
