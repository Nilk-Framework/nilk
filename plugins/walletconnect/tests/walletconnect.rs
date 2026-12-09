//! The WalletConnect connector against a fake backend (#45), and the
//! channel backend against the mock platform.

use std::sync::{Arc, Mutex};

use nilk::prelude::*;
use nilk_test::{MockPlatform, TestApp};
use nilk_walletconnect::{
    BackendEvent, BackendEvents, ConnectArgs, ErrorInfo, InitArgs, Pairing, RequestArgs,
    RequestResult, SessionInfo, TopicArgs, WalletConnect, WalletConnectBackend,
};
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    AccountId, ChainId, ConnectRequest, SignRequest, Status, Wallet, Web3Config, Web3Error,
};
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

#[test]
fn the_channel_backend_speaks_the_documented_protocol() {
    install_config();
    let native = MockPlatform::install();
    native.on("nilk.walletconnect", "init", |args: InitArgs| {
        assert_eq!(args.project_id, "project");
        Ok(())
    });
    native.on("nilk.walletconnect", "connect", |_: ConnectArgs| {
        Ok(Pairing {
            uri: "wc:pairing-2@2".into(),
            pairing_topic: "pairing-2".into(),
        })
    });
    let wallet = Wallet::new();
    wallet.add_connector(WalletConnect::new("project"));
    let mut app = TestApp::with({
        let wallet = wallet.clone();
        move || {
            let wallet = wallet.clone();
            use_hook(move || {
                spawn(async move {
                    let _ = wallet
                        .connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]))
                        .await;
                })
            });
            ui! { Text("x") }
        }
    });
    // Wait for the connect to be made, then answer it as native code would.
    for _ in 0..50 {
        if native
            .calls()
            .contains(&"nilk.walletconnect.connect".to_owned())
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    native.emit(
        "nilk.walletconnect",
        "session",
        &BackendEvent::Proposal {
            pairing_topic: "pairing-2".into(),
            session: Some(session_info()),
            error: None,
        },
    );
    app.settle();
    assert_eq!(
        native.calls(),
        ["nilk.walletconnect.init", "nilk.walletconnect.connect"]
    );
    assert_eq!(wallet.status(), Status::Connected);
}
