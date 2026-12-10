//! The WalletConnect connector against a fake backend (#45), and the
//! Rust backend against a scripted wallet over a fake relay.

use std::sync::{Arc, Mutex};

use nilk::prelude::*;
use nilk_test::TestApp;
use nilk_walletconnect::client::{open_message, parse_pairing_uri};
use nilk_walletconnect::crypto::{KeyPair, SymKey, seal};
use nilk_walletconnect::relay::{Link, Transport};
use nilk_walletconnect::{
    BackendEvent, BackendEvents, ConnectArgs, ErrorInfo, InitArgs, MemoryStore, Pairing,
    RequestArgs, RequestResult, RustBackend, SessionInfo, TopicArgs, WalletConnect,
    WalletConnectBackend,
};
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    AccountId, ChainId, ConnectRequest, SignRequest, Status, Wallet, Web3Config, Web3Error,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;

const ADDRESS: &str = "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed";

/// What the fake wallet does with the next connect.
#[derive(Clone)]
enum Answer {
    Approve,
    Reject,
}

#[derive(Default)]
struct Fake {
    calls: Vec<String>,
    requests: Vec<RequestArgs>,
    events: Option<UnboundedSender<BackendEvent>>,
    answer: Option<Answer>,
    result: String,
}

/// A backend that answers like a wallet app.
#[derive(Clone, Default)]
struct FakeBackend(Arc<Mutex<Fake>>);

impl FakeBackend {
    fn fake(&self) -> std::sync::MutexGuard<'_, Fake> {
        self.0.lock().unwrap()
    }

    fn emit(&self, event: BackendEvent) {
        let tx = self.fake().events.clone().expect("subscribed");
        tx.send(event).unwrap();
    }
}

fn session_info() -> SessionInfo {
    SessionInfo {
        topic: "topic-1".into(),
        accounts: vec![format!("eip155:1:{ADDRESS}")],
        chains: vec!["eip155:1".into()],
        expiry: None,
        peer: None,
    }
}

impl WalletConnectBackend for FakeBackend {
    fn init(&self, args: InitArgs) -> BoxFuture<'_, Result<(), Web3Error>> {
        self.fake()
            .calls
            .push(format!("init {}", args.metadata.redirect));
        Box::pin(async { Ok(()) })
    }

    fn connect(&self, args: ConnectArgs) -> BoxFuture<'_, Result<Pairing, Web3Error>> {
        let chains: Vec<String> = args
            .required
            .values()
            .flat_map(|n| n.chains.clone())
            .collect();
        self.fake()
            .calls
            .push(format!("connect {}", chains.join(",")));
        let answer = self.fake().answer.take().unwrap_or(Answer::Approve);
        // The wallet answers at once, before the connector waits: the
        // connector must keep the early answer.
        self.emit(BackendEvent::Proposal {
            pairing_topic: "pairing-1".into(),
            session: matches!(answer, Answer::Approve).then(session_info),
            error: matches!(answer, Answer::Reject).then(|| ErrorInfo {
                code: Web3Error::USER_REJECTED.into(),
                message: "User rejected.".into(),
            }),
        });
        Box::pin(async {
            Ok(Pairing {
                uri: "wc:pairing-1@2?relay-protocol=irn".into(),
                pairing_topic: "pairing-1".into(),
            })
        })
    }

    fn request(&self, args: RequestArgs) -> BoxFuture<'_, Result<RequestResult, Web3Error>> {
        let result = self.fake().result.clone();
        self.fake().calls.push(format!("request {}", args.method));
        self.fake().requests.push(args);
        Box::pin(async move { Ok(RequestResult { result }) })
    }

    fn disconnect(&self, args: TopicArgs) -> BoxFuture<'_, Result<(), Web3Error>> {
        self.fake().calls.push(format!("disconnect {}", args.topic));
        Box::pin(async { Ok(()) })
    }

    fn sessions(&self) -> BoxFuture<'_, Result<Vec<SessionInfo>, Web3Error>> {
        Box::pin(async { Ok(vec![session_info()]) })
    }

    fn events(&self) -> BackendEvents {
        let (tx, events) = BackendEvents::channel();
        self.fake().events = Some(tx);
        events
    }
}

fn install_config() {
    let _ = Web3Config::new("Example", "example").install();
}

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

fn connected() -> (FakeBackend, Wallet) {
    install_config();
    let backend = FakeBackend::default();
    let wallet = Wallet::new();
    wallet.add_connector(WalletConnect::with_backend("project", backend.clone()));
    run(wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]))).unwrap();
    (backend, wallet)
}

#[test]
fn connects_with_init_first() {
    let (backend, wallet) = connected();
    assert_eq!(
        backend.fake().calls,
        ["init example://", "connect eip155:1"]
    );
    assert_eq!(wallet.status(), Status::Connected);
    let account: AccountId = format!("eip155:1:{ADDRESS}").parse().unwrap();
    assert_eq!(wallet.account(), Some(account));
}

#[test]
fn a_rejected_proposal_is_user_rejected() {
    install_config();
    let backend = FakeBackend::default();
    backend.fake().answer = Some(Answer::Reject);
    let wallet = Wallet::new();
    wallet.add_connector(WalletConnect::with_backend("project", backend.clone()));
    let err =
        run(wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]))).unwrap_err();
    assert_eq!(err, Web3Error::UserRejected);
    assert_eq!(wallet.status(), Status::Disconnected);
}

#[test]
fn a_personal_sign_round_trips() {
    let (backend, wallet) = connected();
    backend.fake().result = "\"0x0102\"".into();
    let account = wallet.account().unwrap();
    // The connector alone: Wallet::sign needs a press, which the hooks
    // tests cover.
    let connector = WalletConnect::with_backend("project", backend.clone());
    let session = wallet.session().unwrap();
    let response = run(async move {
        nilk_web3::Connector::request(&connector, session, SignRequest::message(account, "hi"))
            .await
    })
    .unwrap();
    assert_eq!(response, nilk_web3::SignResponse::Signature(vec![1, 2]));
    let request = backend.fake().requests[0].clone();
    assert_eq!(request.method, "personal_sign");
    assert_eq!(request.chain, "eip155:1");
    assert_eq!(request.params, format!("[\"0x6869\",\"{ADDRESS}\"]"));
}

#[test]
fn the_wallet_ending_the_session_disconnects() {
    let (backend, wallet) = connected();
    backend.emit(BackendEvent::Delete {
        topic: "topic-1".into(),
    });
    // Let the event cross the two forwarding tasks.
    run(async { tokio::time::sleep(std::time::Duration::from_millis(50)).await });
    assert_eq!(wallet.status(), Status::Disconnected);
}

#[test]
fn disconnecting_tells_the_backend() {
    let (backend, wallet) = connected();
    run(wallet.disconnect()).unwrap();
    assert_eq!(backend.fake().calls.last().unwrap(), "disconnect topic-1");
}

/// The other end of the fake relay: frames to the client, and the
/// frames it sends.
type RelayEnds = (
    tokio::sync::mpsc::UnboundedSender<String>,
    tokio::sync::mpsc::UnboundedReceiver<String>,
);

/// A relay transport whose connections the test's wallet thread serves.
struct FakeRelay(Mutex<std::sync::mpsc::Sender<RelayEnds>>);

impl Transport for FakeRelay {
    fn connect(&self, _url: String) -> BoxFuture<'static, Result<Link, String>> {
        let (to_client, recv) = tokio::sync::mpsc::unbounded_channel();
        let (send, from_client) = tokio::sync::mpsc::unbounded_channel();
        let _ = self.0.lock().unwrap().send((to_client, from_client));
        Box::pin(async move { Ok(Link { send, recv }) })
    }
}

/// A wallet app on the other side of the relay: answers the proposal,
/// settles a session for `eip155:1:ADDRESS`, and signs with `0x0102`.
/// Returns every topic the client used.
fn wallet_app(
    ends: std::sync::mpsc::Receiver<RelayEnds>,
    uri: std::sync::mpsc::Receiver<String>,
) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        let timeout = std::time::Duration::from_secs(10);
        let (to_client, mut from_client) = ends.recv_timeout(timeout).expect("the client connects");
        // The URI comes once the client's subscribe and proposal are
        // acknowledged, so it's read when the proposal arrives.
        let mut pairing: Option<(String, SymKey)> = None;
        let keys = KeyPair::generate();
        let mut session: Option<(String, SymKey)> = None;
        let mut topics = Vec::new();
        let mut next_id = 1u64;
        let deliver = |id: &mut u64, topic: &str, message: String| {
            *id += 1;
            let frame = json!({
                "id": *id, "jsonrpc": "2.0", "method": "irn_subscription",
                "params": { "id": "sub", "data": {
                    "topic": topic, "message": message, "publishedAt": 0, "tag": 0,
                }},
            });
            to_client.send(frame.to_string()).unwrap();
        };
        while let Some(frame) = from_client.blocking_recv() {
            let frame: Value = serde_json::from_str(&frame).unwrap();
            let Some(method) = frame["method"].as_str() else {
                continue; // an ack of a delivered message
            };
            let result = match method {
                "irn_subscribe" => json!("sub"),
                "irn_batchSubscribe" => json!(["sub"]),
                _ => json!(true),
            };
            to_client
                .send(json!({ "id": frame["id"], "jsonrpc": "2.0", "result": result }).to_string())
                .unwrap();
            if method != "irn_publish" {
                if let Some(topic) = frame["params"]["topic"].as_str() {
                    topics.push(topic.to_owned());
                }
                continue;
            }
            let topic = frame["params"]["topic"].as_str().unwrap().to_owned();
            let message = frame["params"]["message"].as_str().unwrap();
            topics.push(topic.clone());
            if session.is_none() && pairing.is_none() {
                let uri = uri.recv_timeout(timeout).expect("a pairing URI");
                pairing = Some(parse_pairing_uri(&uri).expect("a valid pairing URI"));
            }
            let (pairing_topic, pairing_key) = pairing.as_ref().expect("paired");
            if &topic == pairing_topic {
                let request = open_message(pairing_key, message).expect("the pairing key opens it");
                if request["method"] != "wc_sessionPropose" {
                    continue;
                }
                let proposer = request["params"]["proposer"]["publicKey"].as_str().unwrap();
                let key = keys.agree_hex(proposer).expect("a valid proposer key");
                let session_topic = key.topic();
                let answer = json!({
                    "id": request["id"], "jsonrpc": "2.0",
                    "result": { "relay": { "protocol": "irn" }, "responderPublicKey": keys.public_hex() },
                });
                deliver(
                    &mut next_id,
                    pairing_topic,
                    seal(pairing_key, answer.to_string().as_bytes()),
                );
                let settle = json!({
                    "id": 9_000_000_000u64, "jsonrpc": "2.0", "method": "wc_sessionSettle",
                    "params": {
                        "relay": { "protocol": "irn" },
                        "namespaces": { "eip155": {
                            "accounts": [format!("eip155:1:{ADDRESS}")],
                            "methods": ["personal_sign"], "events": [],
                        }},
                        "controller": { "publicKey": keys.public_hex(), "metadata": {
                            "name": "Test wallet", "description": "", "url": "https://wallet.test", "icons": [],
                        }},
                        "expiry": 4_000_000_000u64,
                    },
                });
                deliver(
                    &mut next_id,
                    &session_topic,
                    seal(&key, settle.to_string().as_bytes()),
                );
                session = Some((session_topic, key));
            } else if let Some((session_topic, key)) = &session
                && &topic == session_topic
            {
                let message = open_message(key, message).expect("the session key opens it");
                if message["method"] == "wc_sessionRequest" {
                    assert_eq!(message["params"]["request"]["method"], "personal_sign");
                    let answer =
                        json!({ "id": message["id"], "jsonrpc": "2.0", "result": "0x0102" });
                    deliver(
                        &mut next_id,
                        session_topic,
                        seal(key, answer.to_string().as_bytes()),
                    );
                } else if message["method"] == "wc_sessionDelete" {
                    break;
                }
            }
        }
        topics
    })
}

#[test]
fn the_rust_backend_pairs_and_signs_over_a_relay() {
    install_config();
    let (ends_tx, ends) = std::sync::mpsc::channel();
    let opened = Arc::new(Mutex::new(Vec::<String>::new()));
    let backend = RustBackend::with_parts(
        "wss://relay.test",
        Arc::new(FakeRelay(Mutex::new(ends_tx))),
        Arc::new(MemoryStore::new()),
        Arc::new({
            let opened = opened.clone();
            move |url: String| -> BoxFuture<'static, ()> {
                opened.lock().unwrap().push(url);
                Box::pin(async {})
            }
        }),
    );
    let connector = WalletConnect::with_backend("project", backend);
    let (uri_tx, uri) = std::sync::mpsc::channel();
    let mut pairing = connector.pairing_uri();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async move {
            while pairing.changed().await.is_ok() {
                if let Some(uri) = pairing.borrow().clone() {
                    let _ = uri_tx.send(uri);
                    return;
                }
            }
        });
    });
    let wallet_thread = wallet_app(ends, uri);

    let wallet = Wallet::new();
    wallet.add_connector(connector.clone());
    let session =
        run(wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]))).unwrap();
    let account: AccountId = format!("eip155:1:{ADDRESS}").parse().unwrap();
    assert_eq!(session.accounts, vec![account.clone()]);
    assert_eq!(
        session.peer.as_ref().map(|p| p.name.as_str()),
        Some("Test wallet")
    );

    let c = connector.clone();
    let s = session.clone();
    let response = run(async move {
        nilk_web3::Connector::request(&c, s, SignRequest::message(account, "hi")).await
    })
    .unwrap();
    assert_eq!(response, nilk_web3::SignResponse::Signature(vec![1, 2]));

    let c = connector.clone();
    run(async move { nilk_web3::Connector::disconnect(&c, session).await }).unwrap();
    let topics = wallet_thread.join().unwrap();
    // WalletConnect topics are 64 hex digits, without 0x.
    assert!(!topics.is_empty());
    for topic in topics {
        assert_eq!(topic.len(), 64, "{topic}");
        assert!(topic.bytes().all(|b| b.is_ascii_hexdigit()), "{topic}");
    }
}
