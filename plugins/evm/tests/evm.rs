//! nilk-evm against recorded node answers (#54, #55). Local-chain tests
//! come with #78.

use nilk::prelude::*;
use nilk_evm::{Address, EvmClient, TxRequest, U256, parse_units};
use nilk_test::TestApp;
use nilk_web3::mock::MockWallet;
use nilk_web3::rpc::MockTransport;
use nilk_web3::{
    AccountId, Asset, ChainId, ConnectRequest, SignRequest, SignStatus, TransactionPayload, Wallet,
    Web3Error, provide_wallet, use_balance, use_send_transaction,
};
use serde_json::{Value, json};

const FROM: &str = "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed";
const TO: &str = "0xfB6916095ca1df60bB79Ce92cE3Ea74c37c5d359";
const TOKEN: &str = "0xdbF03B407c01E7cD3CBea99509d93f8DDDC8C6FB";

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

/// A 32-byte ABI word for `n`.
fn word(n: u64) -> String {
    format!("{n:064x}")
}

/// ABI encoding of one string return value.
fn abi_string(s: &str) -> String {
    let mut data = hex(s.as_bytes());
    while !data.len().is_multiple_of(64) {
        data.push('0');
    }
    format!("0x{}{}{data}", word(32), word(s.len() as u64))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A node on chain 1 with a balance, a token and fees.
fn node() -> MockTransport {
    nilk_evm::set_rpc_url(ChainId::ETHEREUM, "http://node.test");
    let node = MockTransport::new();
    node.on_rpc("eth_chainId", json!("0x1"))
        .on_rpc("eth_getBalance", json!("0x14d1120d7b160000")) // 1.5 ETH
        .on_rpc("eth_getTransactionCount", json!("0x7"))
        .on_rpc("eth_estimateGas", json!("0x5208")) // 21000
        .on_rpc(
            "eth_getBlockByNumber",
            json!({ "baseFeePerGas": "0x3b9aca00" }),
        ) // 1 gwei
        .on_rpc("eth_maxPriorityFeePerGas", json!("0x59682f00")); // 1.5 gwei
    node
}

fn account() -> AccountId {
    format!("eip155:1:{FROM}").parse().unwrap()
}

#[test]
fn reads_native_and_token_balances() {
    let node = node();
    let client = EvmClient::with_transport(
        ChainId::ETHEREUM,
        "http://node.test",
        node.clone().into_arc(),
    )
    .unwrap();
    let from: Address = FROM.parse().unwrap();
    let wei = run({
        let client = client.clone();
        async move { client.balance(from).await }
    })
    .unwrap();
    assert_eq!(nilk_evm::format_units(wei, 18), "1.5");

    node.on_rpc("eth_call", json!(format!("0x{}", word(2_500_000))));
    let token: Address = TOKEN.parse().unwrap();
    let amount = run({
        let client = client.clone();
        async move { client.erc20_balance(token, from).await }
    })
    .unwrap();
    assert_eq!(amount, U256::from(2_500_000u64));

    let call = node.rpc_requests().last().unwrap().clone();
    assert_eq!(call["method"], "eth_call");
    // balanceOf(owner): the selector, then the owner's address.
    let data = call["params"][0]["data"].as_str().unwrap().to_lowercase();
    assert!(data.starts_with("0x70a08231"), "{data}");
    assert!(data.ends_with(&FROM[2..].to_lowercase()), "{data}");
}

#[test]
fn reads_token_metadata() {
    let node = node();
    let client = EvmClient::with_transport(
        ChainId::ETHEREUM,
        "http://node.test",
        node.clone().into_arc(),
    )
    .unwrap();
    let token: Address = TOKEN.parse().unwrap();
    node.on_rpc("eth_call", json!(abi_string("USDC")));
    let symbol = run({
        let client = client.clone();
        async move { client.erc20_symbol(token).await }
    })
    .unwrap();
    assert_eq!(symbol, "USDC");
}

#[test]
fn use_balance_reads_eip155_through_the_registered_source() {
    let node = node();
    nilk_evm::register_with_transport(node.into_arc());
    let mut app = TestApp::with(move || {
        let balance = use_balance(Some(account()), Asset::Native);
        let text = match (balance.data(), balance.error()) {
            (Some(b), _) => format!("balance {b}"),
            (_, Some(e)) => format!("error {e}"),
            _ => "loading".into(),
        };
        Text::new(text).into()
    });
    app.settle();
    assert!(app.tree().contains("balance 1.5 ETH"), "{}", app.tree());
}

#[test]
fn prepares_an_eip1559_transfer() {
    let node = node();
    let to: Address = TO.parse().unwrap();
    let request = run(nilk_evm::prepare_transaction_with(
        account(),
        TxRequest::transfer(to, parse_units("0.01", 18).unwrap()),
        node.clone().into_arc(),
    ))
    .unwrap();
    let SignRequest::Transaction {
        transaction: TransactionPayload::Json(tx),
        send: true,
        ..
    } = request
    else {
        panic!("not a transaction to send: {request:?}");
    };
    assert_eq!(tx["type"], "0x2");
    assert_eq!(tx["chainId"], "0x1");
    assert_eq!(tx["nonce"], "0x7");
    assert_eq!(tx["value"], "0x2386f26fc10000"); // 0.01 ETH
    assert_eq!(tx["gas"], "0x6270"); // 21000 + 20%
    assert_eq!(tx["maxPriorityFeePerGas"], "0x59682f00");
    assert_eq!(tx["maxFeePerGas"], "0xd09dc300"); // 2 × 1 gwei + 1.5 gwei
    assert_eq!(tx["to"].as_str().unwrap().to_lowercase(), TO.to_lowercase());
}

#[test]
fn refuses_a_node_on_another_chain() {
    let node = node();
    node.on_rpc("eth_chainId", json!("0x89")); // the second answer: 137
    node.on_rpc("eth_chainId", json!("0x89"));
    // The first answer (chain 1) was queued first; use it up.
    let client = EvmClient::with_transport(
        ChainId::ETHEREUM,
        "http://node.test",
        node.clone().into_arc(),
    )
    .unwrap();
    run(async move { client.chain_id().await }).unwrap();
    let err = run(nilk_evm::prepare_transaction_with(
        account(),
        TxRequest::transfer(TO.parse().unwrap(), U256::from(1u8)),
        node.into_arc(),
    ))
    .unwrap_err();
    assert!(
        matches!(err, Web3Error::InvalidRequest(ref m) if m.contains("chain 137")),
        "{err}"
    );
}

#[test]
fn erc20_transfers_call_the_token() {
    let token: Address = TOKEN.parse().unwrap();
    let to: Address = TO.parse().unwrap();
    let tx = TxRequest::erc20_transfer(token, to, U256::from(5u8));
    assert_eq!(tx.to, Some(token));
    assert_eq!(tx.value, U256::ZERO);
    assert_eq!(&tx.data[..4], [0xa9, 0x05, 0x9c, 0xbb]);
}

#[test]
fn a_press_sends_a_prepared_transaction_through_the_wallet() {
    let node = node();
    let mock = MockWallet::new();
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    run(wallet.connect("mock", ConnectRequest::new([ChainId::ETHEREUM]))).unwrap();
    let transport = node.into_arc();
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        let send = use_send_transaction();
        let transport = transport.clone();
        let text = match send.status() {
            SignStatus::Done(hash) => format!("sent {}", &hash[..2]),
            SignStatus::Failed(e) => format!("failed {}", e.code()),
            _ => "idle".into(),
        };
        Column::new()
            .children(widgets![
                Text::new(text),
                Button::new().label("send").on_pressed(move |_| {
                    send.send_with(nilk_evm::prepare_transaction_with(
                        account(),
                        TxRequest::transfer(TO.parse().unwrap(), U256::from(1u8)),
                        transport.clone(),
                    ))
                }),
            ])
            .into()
    });
    app.press_button("send");
    app.settle();
    assert!(app.tree().contains("sent 0x"), "{}", app.tree());
    let SignRequest::Transaction {
        transaction: TransactionPayload::Json(tx),
        ..
    } = &mock.requests()[0]
    else {
        panic!("{:?}", mock.requests());
    };
    assert_eq!(tx["nonce"], Value::from("0x7"));
}

#[test]
fn typed_data_for_another_chain_never_reaches_the_wallet() {
    let mock = MockWallet::new();
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    run(wallet.connect("mock", ConnectRequest::new([ChainId::ETHEREUM]))).unwrap();
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        let sign = nilk_web3::use_sign_message();
        let text = match sign.status() {
            SignStatus::Failed(e) => format!("failed {}", e.code()),
            _ => "idle".into(),
        };
        Column::new()
            .children(widgets![
                Text::new(text),
                Button::new().label("sign").on_pressed(move |_| {
                    sign.sign_typed_data(json!({
                        "domain": { "name": "Example", "chainId": 137 },
                        "types": {}, "primaryType": "Mail", "message": {},
                    }))
                }),
            ])
            .into()
    });
    app.press_button("sign");
    app.settle();
    assert!(
        app.tree().contains("failed invalid_request"),
        "{}",
        app.tree()
    );
    assert!(mock.requests().is_empty());
}
