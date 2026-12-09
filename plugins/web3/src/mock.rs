//! [`MockWallet`]: a scripted [`Connector`] for host tests (#37), behind
//! the `mock` feature.
//!
//! It answers like a wallet app the user is driving: it approves or
//! rejects each request as scripted, can take its time, records what it
//! was asked to sign, and can change accounts or chains or end the session
//! on its own.
//!
//! ```
//! use nilk_web3::mock::{MockWallet, Reply};
//! use nilk_web3::{ChainId, ConnectRequest, Wallet};
//!
//! # tokio_test_block_on(async {
//! let mock = MockWallet::new();
//! let wallet = Wallet::new();
//! wallet.add_connector(mock.clone());
//!
//! let session = wallet
//!     .connect("mock", ConnectRequest::new([ChainId::ETHEREUM]))
//!     .await
//!     .unwrap();
//! assert_eq!(session.accounts, mock.accounts());
//!
//! mock.reply_next(Reply::Reject);
//! // ...press the app's "Sign" button: the request fails with
//! // Web3Error::UserRejected, and mock.requests() holds it.
//! # });
//! # fn tokio_test_block_on(f: impl std::future::Future) {
//! #     tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(f);
//! # }
//! ```

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::caip::{AccountId, ChainId, Namespace};
use crate::wallet::{
    BoxFuture, ConnectRequest, Connector, EventHub, Peer, Session, SignRequest, SignResponse,
    WalletEvent, WalletEvents, Web3Error,
};

/// How the mock answers one request.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    /// Signs: a made-up signature, hash or signed bytes, by request kind.
    Approve,
    /// The user says no: [`Web3Error::UserRejected`].
    Reject,
    /// Fails with this error.
    Fail(Web3Error),
    /// Answers with exactly this.
    Respond(SignResponse),
}

/// A scripted wallet. Clones share the same script and records, so keep a
/// clone to drive it after adding it to a [`Wallet`](crate::Wallet).
#[derive(Clone)]
pub struct MockWallet {
    inner: Arc<Inner>,
}

struct Inner {
    id: String,
    hub: EventHub,
    state: Mutex<MockState>,
}

struct MockState {
    accounts: Vec<AccountId>,
    chains: Vec<ChainId>,
    connect_reply: VecDeque<Reply>,
    replies: VecDeque<Reply>,
    default_reply: Reply,
    delay: Duration,
    requests: Vec<SignRequest>,
    session: Option<Session>,
    sessions_made: u64,
    disconnects: u64,
    expiry: Option<u64>,
}

/// The account a new mock has: the EIP-55 example address on Ethereum.
pub const DEFAULT_ACCOUNT: &str = "eip155:1:0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed";

impl Default for MockWallet {
    fn default() -> MockWallet {
        MockWallet::new()
    }
}

impl MockWallet {
    /// A mock with id `"mock"`, one account on Ethereum mainnet, that
    /// approves everything at once.
    pub fn new() -> MockWallet {
        MockWallet::with_id("mock")
    }

    /// The same, under another connector id (to offer two).
    pub fn with_id(id: impl Into<String>) -> MockWallet {
        let mut state = MockState::empty();
        state.accounts = vec![DEFAULT_ACCOUNT.parse().expect("valid account id")];
        state.chains = vec![ChainId::ETHEREUM];
        MockWallet {
            inner: Arc::new(Inner {
                id: id.into(),
                hub: EventHub::new(),
                state: Mutex::new(state),
            }),
        }
    }

    /// The accounts the wallet shares. Their chains are the chains it
    /// supports, unless [`chains`](Self::chains) adds more.
    pub fn accounts_are(&self, accounts: impl IntoIterator<Item = AccountId>) -> &MockWallet {
        let mut state = self.state();
        state.accounts = accounts.into_iter().collect();
        let chains: Vec<ChainId> = state.accounts.iter().map(|a| a.chain().clone()).collect();
        for chain in chains {
            if !state.chains.contains(&chain) {
                state.chains.push(chain);
            }
        }
        drop(state);
        self
    }

    /// The chains the wallet supports; connecting to others fails with
    /// [`Web3Error::UnsupportedChain`].
    pub fn chains(&self, chains: impl IntoIterator<Item = ChainId>) -> &MockWallet {
        self.state().chains = chains.into_iter().collect();
        self
    }

    /// How the next connect is answered (the default is to approve).
    pub fn connect_reply(&self, reply: Reply) -> &MockWallet {
        self.state().connect_reply.push_back(reply);
        self
    }

    /// How the next sign request is answered, after any queued before it.
    pub fn reply_next(&self, reply: Reply) -> &MockWallet {
        self.state().replies.push_back(reply);
        self
    }

    /// How requests are answered once the queued replies run out.
    pub fn reply_always(&self, reply: Reply) -> &MockWallet {
        self.state().default_reply = reply;
        self
    }

    /// How long the "user" takes to answer each connect or request.
    pub fn delay(&self, delay: Duration) -> &MockWallet {
        self.state().delay = delay;
        self
    }

    /// When new sessions end on their own, in seconds since the Unix
    /// epoch.
    pub fn session_expiry(&self, expiry: Option<u64>) -> &MockWallet {
        self.state().expiry = expiry;
        self
    }

    /// The accounts the wallet shares.
    pub fn accounts(&self) -> Vec<AccountId> {
        self.state().accounts.clone()
    }

    /// Every sign request the wallet received, oldest first, whatever the
    /// answer.
    pub fn requests(&self) -> Vec<SignRequest> {
        self.state().requests.clone()
    }

    /// The live session, as the wallet sees it.
    pub fn session(&self) -> Option<Session> {
        self.state().session.clone()
    }

    /// How many times the app ended a session.
    pub fn disconnects(&self) -> u64 {
        self.state().disconnects
    }

    // -- things the wallet does on its own -------------------------------

    /// The user picks other accounts in the wallet.
    pub fn change_accounts(&self, accounts: impl IntoIterator<Item = AccountId>) {
        let accounts: Vec<AccountId> = accounts.into_iter().collect();
        {
            let mut state = self.state();
            state.accounts = accounts.clone();
            if let Some(session) = &mut state.session {
                session.accounts = accounts.clone();
            }
        }
        self.inner.hub.send(WalletEvent::AccountsChanged(accounts));
    }

    /// The user moves the wallet to `chain`.
    pub fn change_chain(&self, chain: ChainId) {
        {
            let mut state = self.state();
            if let Some(session) = &mut state.session {
                session.chains.retain(|c| *c != chain);
                session.chains.insert(0, chain.clone());
            }
        }
        self.inner.hub.send(WalletEvent::ChainChanged(chain));
    }

    /// The wallet ends the session (the user disconnects there, or it
    /// expires).
    pub fn end_session(&self, reason: Option<&str>) {
        if self.state().session.take().is_some() {
            self.inner.hub.send(WalletEvent::Disconnected {
                reason: reason.map(str::to_owned),
            });
        }
    }

    // --------------------------------------------------------------------

    fn state(&self) -> std::sync::MutexGuard<'_, MockState> {
        self.inner.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn wait(&self) {
        let delay = self.state().delay;
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
    }

    fn approve(request: &SignRequest) -> SignResponse {
        match request {
            SignRequest::Message { message, .. } => {
                SignResponse::Signature(fake_signature(message))
            }
            SignRequest::TypedData { data, .. } => {
                SignResponse::Signature(fake_signature(data.to_string().as_bytes()))
            }
            SignRequest::Transaction {
                transaction, send, ..
            } => {
                let bytes = match transaction {
                    crate::wallet::TransactionPayload::Json(v) => v.to_string().into_bytes(),
                    crate::wallet::TransactionPayload::Bytes(b) => b.clone(),
                };
                if *send {
                    let hash: String = fake_signature(&bytes)[..32]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect();
                    SignResponse::TransactionHash(format!("0x{hash}"))
                } else {
                    let mut signed = bytes;
                    signed.extend(fake_signature(&signed));
                    SignResponse::SignedTransaction(signed)
                }
            }
            SignRequest::Raw { .. } => SignResponse::Raw(serde_json::Value::Null),
        }
    }
}

impl MockState {
    fn empty() -> MockState {
        MockState {
            accounts: Vec::new(),
            chains: Vec::new(),
            connect_reply: VecDeque::new(),
            replies: VecDeque::new(),
            default_reply: Reply::Approve,
            delay: Duration::ZERO,
            requests: Vec::new(),
            session: None,
            sessions_made: 0,
            disconnects: 0,
            expiry: None,
        }
    }
}

/// 65 made-up bytes that depend on `data` (not a real signature).
fn fake_signature(data: &[u8]) -> Vec<u8> {
    let mut x: u64 = 0xcbf2_9ce4_8422_2325;
    (0..65)
        .map(|i| {
            for &b in data.iter().chain(&[i as u8]) {
                x = (x ^ b as u64).wrapping_mul(0x0100_0000_01b3);
            }
            (x >> 32) as u8
        })
        .collect()
}

impl Connector for MockWallet {
    fn id(&self) -> &str {
        &self.inner.id
    }

    fn name(&self) -> &str {
        "Mock wallet"
    }

    fn namespaces(&self) -> Vec<Namespace> {
        let mut out: Vec<Namespace> = Vec::new();
        for chain in &self.state().chains {
            let ns = Namespace::new(chain.namespace()).expect("valid namespace");
            if !out.contains(&ns) {
                out.push(ns);
            }
        }
        out
    }

    fn connect(&self, request: ConnectRequest) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            self.wait().await;
            let mut state = self.state();
            match state.connect_reply.pop_front().unwrap_or(Reply::Approve) {
                Reply::Approve | Reply::Respond(_) => {}
                Reply::Reject => return Err(Web3Error::UserRejected),
                Reply::Fail(e) => return Err(e),
            }
            if let Some(chain) = request.chains.iter().find(|c| !state.chains.contains(c)) {
                return Err(Web3Error::UnsupportedChain(chain.clone()));
            }
            let chains: Vec<ChainId> = request
                .chains
                .iter()
                .chain(
                    request
                        .optional_chains
                        .iter()
                        .filter(|c| state.chains.contains(c)),
                )
                .cloned()
                .collect();
            state.sessions_made += 1;
            let session = Session {
                id: format!("mock-session-{}", state.sessions_made),
                connector: self.inner.id.clone(),
                accounts: state
                    .accounts
                    .iter()
                    .filter(|a| chains.contains(a.chain()))
                    .cloned()
                    .collect(),
                chains,
                expiry: state.expiry,
                peer: Some(Peer {
                    name: "Mock wallet".into(),
                    url: None,
                    icon: None,
                }),
            };
            state.session = Some(session.clone());
            Ok(session)
        })
    }

    fn disconnect(&self, session: Session) -> BoxFuture<'_, Result<(), Web3Error>> {
        Box::pin(async move {
            let mut state = self.state();
            if state.session.as_ref().is_some_and(|s| s.id == session.id) {
                state.session = None;
            }
            state.disconnects += 1;
            Ok(())
        })
    }

    fn request(
        &self,
        session: Session,
        request: SignRequest,
    ) -> BoxFuture<'_, Result<SignResponse, Web3Error>> {
        Box::pin(async move {
            self.state().requests.push(request.clone());
            self.wait().await;
            let mut state = self.state();
            if state.session.as_ref().is_none_or(|s| s.id != session.id) {
                return Err(Web3Error::NotConnected);
            }
            let reply = state
                .replies
                .pop_front()
                .unwrap_or_else(|| state.default_reply.clone());
            drop(state);
            match reply {
                Reply::Approve => Ok(MockWallet::approve(&request)),
                Reply::Respond(response) => Ok(response),
                Reply::Reject => Err(Web3Error::UserRejected),
                Reply::Fail(e) => Err(e),
            }
        })
    }

    fn switch_chain(
        &self,
        session: Session,
        chain: ChainId,
    ) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            self.wait().await;
            let mut state = self.state();
            if !state.chains.contains(&chain) {
                return Err(Web3Error::UnsupportedChain(chain));
            }
            let live = state
                .session
                .as_mut()
                .filter(|s| s.id == session.id)
                .ok_or(Web3Error::NotConnected)?;
            live.chains.retain(|c| *c != chain);
            live.chains.insert(0, chain);
            Ok(live.clone())
        })
    }

    fn events(&self) -> WalletEvents {
        self.inner.hub.subscribe()
    }
}
