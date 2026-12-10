//! The MWA connector over a fake backend, and the native backend's wire
//! format over a mock native side.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};

use nilk::plugin::{Bytes, PluginError};
use nilk_solana_mwa::{
    AuthToken, Authorization, AuthorizeArgs, DeauthorizeArgs, Identity, MemoryTokenStore,
    MwaAccount, MwaBackend, NativeBackend, SignArgs, Signed, SolanaMwa, StoredAuth, code,
};
use nilk_test::MockPlatform;
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    ChainId, ConnectRequest, Connector, SignRequest, SignResponse, TransactionPayload, Web3Error,
};

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn key(last: u8) -> Vec<u8> {
    let mut key = vec![0; 32];
    key[31] = last;
    key
}

fn authorization(token: &str, keys: &[Vec<u8>]) -> Authorization {
    Authorization {
        auth_token: AuthToken::new(token),
        accounts: keys
            .iter()
            .map(|k| MwaAccount {
                public_key: Bytes(k.clone()),
                label: Some("Main".into()),
                chains: None,
            })
            .collect(),
        wallet_uri_base: Some("https://wallet.example/mwa".into()),
        wallet_icon: None,
    }
}

/// What the fake was called with.
#[derive(Debug, Clone, PartialEq)]
enum Called {
    Authorize(AuthorizeArgs),
    Deauthorize(DeauthorizeArgs),
    Sign(&'static str, SignArgs),
}

/// A wallet that answers from a script.
#[derive(Clone, Default)]
struct Fake {
    calls: Arc<Mutex<Vec<Called>>>,
    authorize: Arc<Mutex<VecDeque<Result<Authorization, PluginError>>>>,
    sign: Arc<Mutex<VecDeque<Result<Signed, PluginError>>>>,
}

impl Fake {
    fn on_authorize(&self, answer: Result<Authorization, PluginError>) -> &Fake {
        self.authorize.lock().unwrap().push_back(answer);
        self
    }

    fn on_sign(&self, answer: Result<Signed, PluginError>) -> &Fake {
        self.sign.lock().unwrap().push_back(answer);
        self
    }

    fn calls(&self) -> Vec<Called> {
        self.calls.lock().unwrap().clone()
    }

    fn signed(
        &self,
        method: &'static str,
        args: SignArgs,
    ) -> BoxFuture<'_, Result<Signed, PluginError>> {
        self.calls.lock().unwrap().push(Called::Sign(method, args));
        let answer = self
            .sign
            .lock()
            .unwrap()
            .pop_front()
            .expect("a scripted sign answer");
        Box::pin(async move { answer })
    }
}

impl MwaBackend for Fake {
    fn available(&self) -> BoxFuture<'_, Result<bool, PluginError>> {
        Box::pin(async { Ok(true) })
    }

    fn authorize(&self, args: AuthorizeArgs) -> BoxFuture<'_, Result<Authorization, PluginError>> {
        self.calls.lock().unwrap().push(Called::Authorize(args));
        let answer = self
            .authorize
            .lock()
            .unwrap()
            .pop_front()
            .expect("a scripted authorize answer");
        Box::pin(async move { answer })
    }

    fn deauthorize(&self, args: DeauthorizeArgs) -> BoxFuture<'_, Result<(), PluginError>> {
        self.calls.lock().unwrap().push(Called::Deauthorize(args));
        Box::pin(async { Ok(()) })
    }

    fn sign_transactions(&self, args: SignArgs) -> BoxFuture<'_, Result<Signed, PluginError>> {
        self.signed("sign_transactions", args)
    }

    fn sign_and_send_transactions(
        &self,
        args: SignArgs,
    ) -> BoxFuture<'_, Result<Signed, PluginError>> {
        self.signed("sign_and_send_transactions", args)
    }

    fn sign_messages(&self, args: SignArgs) -> BoxFuture<'_, Result<Signed, PluginError>> {
        self.signed("sign_messages", args)
    }
}

fn connector() -> (SolanaMwa, Fake, MemoryTokenStore) {
    let fake = Fake::default();
    let store = MemoryTokenStore::new();
    let mwa = SolanaMwa::with_backend(fake.clone(), store.clone());
    mwa.set_identity(Identity {
        uri: Some("https://example.com".into()),
        icon: Some("/icon.png".into()),
        name: Some("Example".into()),
    });
    (mwa, fake, store)
}

fn authorize_args(calls: &[Called], i: usize) -> AuthorizeArgs {
    match &calls[i] {
        Called::Authorize(args) => args.clone(),
        other => panic!("not an authorize: {other:?}"),
    }
}

#[test]
fn connect_authorizes_and_keeps_the_token() {
    let (mwa, fake, store) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA_DEVNET]))).unwrap();

    assert_eq!(session.connector, "solana-mwa");
    assert_eq!(session.chains, [ChainId::SOLANA_DEVNET]);
    assert_eq!(
        session.account().unwrap().address(),
        "11111111111111111111111111111112"
    );
    assert_eq!(session.peer.as_ref().unwrap().name, "wallet.example");

    let args = authorize_args(&fake.calls(), 0);
    assert_eq!(args.chain, "solana:devnet");
    assert_eq!(args.auth_token, None);
    assert_eq!(args.identity.name.as_deref(), Some("Example"));

    assert_eq!(
        store.contents(),
        Some(StoredAuth {
            auth_token: AuthToken::new("t1"),
            chain: ChainId::SOLANA_DEVNET.to_string(),
        })
    );
}

#[test]
fn a_later_connect_reauthorizes_with_the_kept_token() {
    let (mwa, fake, store) = connector();
    block_on(store_token(&store, "kept", ChainId::SOLANA));
    fake.on_authorize(Ok(authorization("t2", &[key(1)])));
    block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();

    let args = authorize_args(&fake.calls(), 0);
    assert_eq!(args.auth_token, Some(AuthToken::new("kept")));
    assert_eq!(store.contents().unwrap().auth_token, AuthToken::new("t2"));
}

#[test]
fn a_token_for_another_cluster_is_not_sent() {
    let (mwa, fake, store) = connector();
    block_on(store_token(&store, "mainnet", ChainId::SOLANA));
    fake.on_authorize(Ok(authorization("dev", &[key(1)])));
    block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA_DEVNET]))).unwrap();
    assert_eq!(authorize_args(&fake.calls(), 0).auth_token, None);
}

#[test]
fn a_refused_kept_token_is_forgotten_and_connect_asks_afresh() {
    let (mwa, fake, store) = connector();
    block_on(store_token(&store, "stale", ChainId::SOLANA));
    fake.on_authorize(Err(PluginError::new(code::AUTH_FAILED, "no")))
        .on_authorize(Ok(authorization("fresh", &[key(1)])));
    block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();

    let calls = fake.calls();
    assert_eq!(
        authorize_args(&calls, 0).auth_token,
        Some(AuthToken::new("stale"))
    );
    assert_eq!(authorize_args(&calls, 1).auth_token, None);
    assert_eq!(
        store.contents().unwrap().auth_token,
        AuthToken::new("fresh")
    );
}

#[test]
fn connect_errors_map_to_web3_errors() {
    let cases = [
        (code::USER_REJECTED, Web3Error::UserRejected),
        (
            code::WALLET_NOT_INSTALLED,
            Web3Error::WalletNotInstalled("a Mobile Wallet Adapter wallet".into()),
        ),
        (
            code::CHAIN_NOT_SUPPORTED,
            Web3Error::UnsupportedChain(ChainId::SOLANA),
        ),
        (code::CANCELLED, Web3Error::Cancelled),
    ];
    for (code, expected) in cases {
        let (mwa, fake, store) = connector();
        fake.on_authorize(Err(PluginError::new(code, "x")));
        let e = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap_err();
        assert_eq!(e, expected, "{code}");
        assert_eq!(store.contents(), None);
    }
}

#[test]
fn connect_refuses_other_chains() {
    let (mwa, fake, _) = connector();
    let e = block_on(mwa.connect(ConnectRequest::new([ChainId::ETHEREUM]))).unwrap_err();
    assert_eq!(e, Web3Error::UnsupportedChain(ChainId::ETHEREUM));
    assert!(fake.calls().is_empty());
}

#[test]
fn signs_a_message_with_the_session_token() {
    let (mwa, fake, _) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    fake.on_sign(Ok(Signed {
        auth: authorization("t1", &[key(1)]),
        payloads: vec![Bytes(vec![5; 64])],
    }));
    let account = session.account().unwrap().clone();
    let answer = block_on(mwa.request(session, SignRequest::message(account, "hello"))).unwrap();
    assert_eq!(answer, SignResponse::Signature(vec![5; 64]));

    let Called::Sign(method, args) = &fake.calls()[1] else {
        panic!("not a sign call");
    };
    assert_eq!(*method, "sign_messages");
    assert_eq!(args.auth.auth_token, Some(AuthToken::new("t1")));
    assert_eq!(args.auth.chain, "solana:mainnet");
    assert_eq!(args.payloads, [Bytes(b"hello".to_vec())]);
    assert_eq!(args.addresses, [Bytes(key(1))]);
}

#[test]
fn sends_a_transaction_and_answers_its_base58_signature() {
    let (mwa, fake, store) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    // The wallet hands out a new token with the signature.
    fake.on_sign(Ok(Signed {
        auth: authorization("t2", &[key(1)]),
        payloads: vec![Bytes(vec![0; 64])],
    }));
    let request = SignRequest::Transaction {
        account: session.account().unwrap().clone(),
        transaction: TransactionPayload::Bytes(vec![1, 2, 3]),
        send: true,
    };
    let answer = block_on(mwa.request(session, request)).unwrap();
    assert_eq!(answer, SignResponse::TransactionHash("1".repeat(64)));
    assert!(matches!(
        fake.calls()[1],
        Called::Sign("sign_and_send_transactions", _)
    ));
    assert_eq!(store.contents().unwrap().auth_token, AuthToken::new("t2"));
}

#[test]
fn signs_a_transaction_without_sending() {
    let (mwa, fake, _) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    fake.on_sign(Ok(Signed {
        auth: authorization("t1", &[key(1)]),
        payloads: vec![Bytes(vec![9, 9])],
    }));
    let request = SignRequest::Transaction {
        account: session.account().unwrap().clone(),
        transaction: TransactionPayload::Bytes(vec![1, 2, 3]),
        send: false,
    };
    let answer = block_on(mwa.request(session, request)).unwrap();
    assert_eq!(answer, SignResponse::SignedTransaction(vec![9, 9]));
    assert!(matches!(
        fake.calls()[1],
        Called::Sign("sign_transactions", _)
    ));
}

#[test]
fn a_revoked_token_ends_the_session() {
    let (mwa, fake, store) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    fake.on_sign(Err(PluginError::new(code::AUTH_FAILED, "revoked")));
    let account = session.account().unwrap().clone();
    let e = block_on(mwa.request(session.clone(), SignRequest::message(account.clone(), "hi")))
        .unwrap_err();
    assert_eq!(e, Web3Error::SessionExpired);
    assert_eq!(store.contents(), None);
    // Nothing to sign with any more.
    let e = block_on(mwa.request(session, SignRequest::message(account, "hi"))).unwrap_err();
    assert_eq!(e, Web3Error::NotConnected);
}

#[test]
fn a_declined_signature_is_user_rejected() {
    let (mwa, fake, store) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    fake.on_sign(Err(PluginError::new(code::USER_REJECTED, "declined")));
    let account = session.account().unwrap().clone();
    let e = block_on(mwa.request(session, SignRequest::message(account, "hi"))).unwrap_err();
    assert!(e.is_user_rejected());
    // The session lives on.
    assert!(store.contents().is_some());
}

#[test]
fn signing_without_a_session_is_not_connected() {
    let (mwa, _, _) = connector();
    let account = ChainId::SOLANA
        .account("11111111111111111111111111111112")
        .unwrap();
    let session = nilk_web3::Session {
        id: "x".into(),
        connector: "solana-mwa".into(),
        accounts: vec![account.clone()],
        chains: vec![ChainId::SOLANA],
        expiry: None,
        peer: None,
    };
    let e = block_on(mwa.request(session, SignRequest::message(account, "hi"))).unwrap_err();
    assert_eq!(e, Web3Error::NotConnected);
}

#[test]
fn disconnect_forgets_the_token_without_opening_the_wallet() {
    let (mwa, fake, store) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    block_on(mwa.disconnect(session)).unwrap();
    assert_eq!(store.contents(), None);
    assert_eq!(fake.calls().len(), 1);
}

#[test]
fn deauthorize_revokes_the_token_in_the_wallet() {
    let (mwa, fake, store) = connector();
    fake.on_authorize(Ok(authorization("t1", &[key(1)])));
    block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    block_on(mwa.deauthorize()).unwrap();
    assert_eq!(
        fake.calls()[1],
        Called::Deauthorize(DeauthorizeArgs {
            auth_token: AuthToken::new("t1")
        })
    );
    assert_eq!(store.contents(), None);
}

#[test]
fn tokens_stay_out_of_debug_output() {
    let auth = authorization("very-secret-token", &[key(1)]);
    assert!(!format!("{auth:?}").contains("very-secret-token"));
    let stored = StoredAuth {
        auth_token: AuthToken::new("very-secret-token"),
        chain: "solana:x".into(),
    };
    assert!(!format!("{stored:?}").contains("very-secret-token"));
}

async fn store_token(store: &MemoryTokenStore, token: &str, chain: ChainId) {
    use nilk_solana_mwa::TokenStore;
    store
        .save(StoredAuth {
            auth_token: AuthToken::new(token),
            chain: chain.to_string(),
        })
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// The native backend's wire format

#[derive(serde::Deserialize)]
struct WireAuthorize {
    identity: WireIdentity,
    chain: String,
    auth_token: Option<String>,
}

#[derive(serde::Deserialize)]
struct WireIdentity {
    uri: Option<String>,
    icon: Option<String>,
    name: Option<String>,
}

#[derive(serde::Deserialize)]
struct WireSign {
    auth: WireAuthorize,
    payloads: Vec<Bytes>,
    addresses: Vec<Bytes>,
}

#[test]
fn the_native_backend_speaks_the_channel_format() {
    let native = MockPlatform::install();
    native.on("nilk.solana_mwa", "authorize", |args: WireAuthorize| {
        assert_eq!(args.chain, "solana:mainnet");
        assert_eq!(args.auth_token, None);
        assert_eq!(args.identity.uri.as_deref(), Some("https://example.com"));
        assert_eq!(args.identity.icon, None);
        assert_eq!(args.identity.name.as_deref(), Some("Example"));
        // As the Kotlin side answers: nulls for what the wallet left out.
        Ok(std::collections::BTreeMap::from([
            ("auth_token", WireValue::Text("t1".into())),
            (
                "accounts",
                WireValue::List(vec![WireValue::Map(vec![
                    ("public_key", WireValue::Bytes(key(1))),
                    ("label", WireValue::Null),
                    ("chains", WireValue::Null),
                ])]),
            ),
            ("wallet_uri_base", WireValue::Null),
            ("wallet_icon", WireValue::Null),
        ]))
    });
    native.on("nilk.solana_mwa", "sign_messages", |args: WireSign| {
        assert_eq!(args.auth.auth_token.as_deref(), Some("t1"));
        assert_eq!(args.payloads, [Bytes(b"hi".to_vec())]);
        assert_eq!(args.addresses, [Bytes(key(1))]);
        Ok(std::collections::BTreeMap::from([
            (
                "auth",
                WireValue::Map(vec![
                    ("auth_token", WireValue::Text("t1".into())),
                    (
                        "accounts",
                        WireValue::List(vec![WireValue::Map(vec![(
                            "public_key",
                            WireValue::Bytes(key(1)),
                        )])]),
                    ),
                ]),
            ),
            (
                "payloads",
                WireValue::List(vec![WireValue::Bytes(vec![7; 64])]),
            ),
        ]))
    });

    let mwa = SolanaMwa::with_backend(NativeBackend, MemoryTokenStore::new());
    mwa.set_identity(Identity {
        uri: Some("https://example.com".into()),
        icon: None,
        name: Some("Example".into()),
    });
    let session = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap();
    let account = session.account().unwrap().clone();
    assert_eq!(account.address(), "11111111111111111111111111111112");
    let answer = block_on(mwa.request(session, SignRequest::message(account, "hi"))).unwrap();
    assert_eq!(answer, SignResponse::Signature(vec![7; 64]));
    assert_eq!(
        native.calls(),
        ["nilk.solana_mwa.authorize", "nilk.solana_mwa.sign_messages"]
    );
}

#[test]
fn ios_answers_unsupported() {
    let native = MockPlatform::install();
    for method in ["available", "authorize"] {
        native.on("nilk.solana_mwa", method, |_: serde_json::Value| {
            Err::<(), _>(PluginError::new(
                "unsupported",
                "Solana Mobile Wallet Adapter is only available on Android",
            ))
        });
    }
    let mwa = SolanaMwa::with_backend(NativeBackend, MemoryTokenStore::new());
    assert!(!block_on(mwa.is_available()).unwrap());
    let e = block_on(mwa.connect(ConnectRequest::new([ChainId::SOLANA]))).unwrap_err();
    assert!(e.to_string().contains("only available on Android"));
}

/// A CBOR value as the Kotlin side builds it: maps, lists, byte arrays,
/// strings and nulls.
enum WireValue {
    Null,
    Text(String),
    Bytes(Vec<u8>),
    List(Vec<WireValue>),
    Map(Vec<(&'static str, WireValue)>),
}

impl serde::Serialize for WireValue {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self {
            WireValue::Null => s.serialize_none(),
            WireValue::Text(t) => s.serialize_str(t),
            WireValue::Bytes(b) => s.serialize_bytes(b),
            WireValue::List(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            WireValue::Map(entries) => {
                let mut map = s.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}
