//! nilk-solana against recorded node answers (#56, #57). Validator tests
//! come with #78.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use nilk::prelude::*;
use nilk_solana::{Pubkey, SolanaClient, associated_token_address, programs};
use nilk_test::TestApp;
use nilk_web3::mock::MockWallet;
use nilk_web3::rpc::MockTransport;
use nilk_web3::{
    AccountId, Asset, ChainId, ConnectRequest, SignRequest, SignStatus, TransactionPayload, Wallet,
    Web3Error, provide_wallet, use_balance, use_send_transaction,
};
use serde_json::json;

const OWNER: &str = "7S3P4HxJpyyigGzodYwHtCxZyUQe9JiBMHyRWXArAaKv";
const TO: &str = "9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM";
const USDC: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const BLOCKHASH: &str = "EkSnNWid2cvwEVnVx9aBqawnmiCNiDgp3gUdkDPTKN1N";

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
    ChainId::SOLANA.account(OWNER).unwrap()
}

/// Mint account data: 44 bytes, then the decimals.
fn mint_data(decimals: u8) -> String {
    let mut data = vec![0u8; 82];
    data[44] = decimals;
    BASE64.encode(data)
}

/// A mainnet node with a balance, a blockhash and the USDC mint.
fn node() -> MockTransport {
    nilk_solana::set_rpc_url(ChainId::SOLANA, "http://solana.test");
    let node = MockTransport::new();
    node.on_rpc("getGenesisHash", json!("5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d"))
        .on_rpc("getBalance", json!({ "context": { "slot": 1 }, "value": 1_500_000_000u64 }))
        .on_rpc(
            "getLatestBlockhash",
            json!({ "context": { "slot": 1 }, "value": { "blockhash": BLOCKHASH, "lastValidBlockHeight": 100 } }),
        );
    node
}

fn client(node: &MockTransport) -> SolanaClient {
    SolanaClient::with_transport(
        ChainId::SOLANA,
        "http://solana.test",
        node.clone().into_arc(),
    )
    .unwrap()
}

#[test]
fn use_balance_reads_sol() {
    let node = node();
    nilk_solana::register_with_transport(node.into_arc());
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
    assert!(app.tree().contains("balance 1.5 SOL"), "{}", app.tree());
}

#[test]
fn sums_token_accounts() {
    let node = node();
    let token_account = |amount: &str| json!({ "account": { "data": { "parsed": { "info": { "tokenAmount": { "amount": amount, "decimals": 6 } } } } } });
    node.on_rpc(
        "getTokenAccountsByOwner",
        json!({ "context": { "slot": 1 }, "value": [token_account("1000000"), token_account("500000")] }),
    );
    let client = client(&node);
    let owner: Pubkey = OWNER.parse().unwrap();
    let mint: Pubkey = USDC.parse().unwrap();
    let (amount, decimals) = run(async move { client.token_balance(&owner, &mint).await }).unwrap();
    assert_eq!((amount, decimals), (1_500_000, 6));
}

#[test]
fn a_sol_transfer_is_a_legacy_transaction_for_the_wallet() {
    let node = node();
    let to: Pubkey = TO.parse().unwrap();
    let request = run(nilk_solana::prepare_sol_transfer(
        client(&node),
        account(),
        to,
        5_000,
    ))
    .unwrap();
    let SignRequest::Transaction {
        transaction: TransactionPayload::Bytes(tx),
        send: true,
        ..
    } = request
    else {
        panic!("{request:?}");
    };
    // One empty signature slot, then the message: 1 signer, 3 keys.
    assert_eq!(tx[0], 1);
    assert_eq!(&tx[1..65], [0; 64]);
    let message = &tx[65..];
    assert_eq!(&message[..4], [1, 0, 1, 3]);
    assert_eq!(&message[4..36], OWNER.parse::<Pubkey>().unwrap().0);
    let blockhash: Pubkey = BLOCKHASH.parse().unwrap();
    assert_eq!(&message[4 + 96..4 + 128], blockhash.0);
    assert!(tx.ends_with(&5_000u64.to_le_bytes()));
}

#[test]
fn an_spl_transfer_creates_the_missing_token_account() {
    let node = node();
    let mint: Pubkey = USDC.parse().unwrap();
    let to: Pubkey = TO.parse().unwrap();
    // The mint (owned by the Token program), then no destination account.
    node.on_rpc(
        "getAccountInfo",
        json!({ "context": { "slot": 1 }, "value": { "lamports": 1, "owner": programs::token(), "data": [mint_data(6), "base64"] } }),
    );
    node.on_rpc(
        "getAccountInfo",
        json!({ "context": { "slot": 1 }, "value": null }),
    );
    let request = run(nilk_solana::prepare_spl_transfer(
        client(&node),
        account(),
        mint,
        to,
        2_500_000,
    ))
    .unwrap();
    let SignRequest::Transaction {
        transaction: TransactionPayload::Bytes(tx),
        ..
    } = request
    else {
        panic!("{request:?}");
    };
    let has = |key: Pubkey| tx.windows(32).any(|w| w == key.0);
    assert!(has(programs::associated_token()));
    assert!(has(associated_token_address(
        &to,
        &mint,
        &programs::token()
    )));
    // transfer_checked: 12, the amount, the decimals.
    let mut data = vec![12];
    data.extend(2_500_000u64.to_le_bytes());
    data.push(6);
    assert!(tx.ends_with(&data));
}

#[test]
fn refuses_a_node_of_another_cluster() {
    let node = node();
    node.on_rpc(
        "getGenesisHash",
        json!("EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG"),
    ); // devnet
    node.on_rpc(
        "getGenesisHash",
        json!("EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG"),
    );
    let c = client(&node);
    run(async move { c.check_chain().await }).unwrap(); // the mainnet answer queued first
    let err = run(nilk_solana::prepare_sol_transfer(
        client(&node),
        account(),
        TO.parse().unwrap(),
        1,
    ))
    .unwrap_err();
    assert!(
        matches!(err, Web3Error::InvalidRequest(ref m) if m.contains("genesis")),
        "{err}"
    );
}

#[test]
fn a_press_sends_the_transfer_through_the_wallet() {
    let node = node();
    let mock = MockWallet::new();
    mock.accounts_are([account()]);
    let wallet = Wallet::new();
    wallet.add_connector(mock.clone());
    run(wallet.connect("mock", ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    let client = client(&node);
    let mut app = TestApp::with(move || {
        provide_wallet(wallet.clone());
        let send = use_send_transaction();
        let client = client.clone();
        let text = match send.status() {
            SignStatus::Done(_) => "sent".to_owned(),
            SignStatus::Failed(e) => format!("failed {}", e.code()),
            _ => "idle".into(),
        };
        Column::new()
            .children(widgets![
                Text::new(text),
                Button::new().label("send").on_pressed(move |_| {
                    send.send_with(nilk_solana::prepare_sol_transfer(
                        client.clone(),
                        account(),
                        TO.parse().unwrap(),
                        1,
                    ))
                }),
            ])
            .into()
    });
    app.press_button("send");
    app.settle();
    assert!(app.tree().contains("sent"), "{}", app.tree());
    assert_eq!(mock.requests().len(), 1);
}
