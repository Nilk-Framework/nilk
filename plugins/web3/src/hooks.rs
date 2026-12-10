//! Hooks for components: the wallet's state (#38), balances and signing
//! (#39).
//!
//! They read the [`Wallet`] given with [`provide_wallet`] above the
//! component, or [`Wallet::global`].
//!
//! ```ignore
//! #[component]
//! fn Account() -> Element {
//!     let wallet = use_wallet();
//!     let sign = use_sign_message();
//!     match wallet.account() {
//!         None => ui! {
//!             Button(label: "Connect", on_pressed: move |_| {
//!                 wallet.connect("walletconnect", ConnectRequest::new([ChainId::ETHEREUM]))
//!             })
//!         },
//!         Some(account) => ui! {
//!             Column {
//!                 Text(shorten(account.address(), 4))
//!                 // Signing only starts from a press: sign() checks.
//!                 Button(label: "Sign in", on_pressed: move |_| sign.sign("Sign in to Example"))
//!             }
//!         },
//!     }
//! }
//! ```

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use nilk::{
    AppState, Resource, Signal, TaskHandle, UserAction, spawn_then, task, ui_channel,
    use_app_state, use_context, use_hook, use_resource,
};
use serde::{Deserialize, Serialize};

use crate::caip::{AccountId, ChainId};
use crate::wallet::{
    BoxFuture, ConnectRequest, ConnectorInfo, Session, SignRequest, SignResponse, Status,
    TransactionPayload, Wallet, Web3Error,
};

/// Gives `wallet` to this component and the ones below it, for the hooks
/// here (instead of [`Wallet::global`]).
pub fn provide_wallet(wallet: Wallet) {
    nilk::provide_context(wallet);
}

/// The wallet hooks read: the nearest [`provide_wallet`], else the global
/// one. Call it while rendering.
pub fn use_wallet_handle() -> Wallet {
    use_context::<Wallet>().unwrap_or_else(Wallet::global)
}

// ---------------------------------------------------------------------------
// use_wallet (#38)

/// The wallet's state at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WalletState {
    pub status: Status,
    pub session: Option<Session>,
}

impl WalletState {
    fn of(wallet: &Wallet) -> WalletState {
        WalletState {
            status: wallet.status(),
            session: wallet.session(),
        }
    }
}

/// The wallet, for a component: its state as signals (reading them
/// re-renders the component when they change) and actions that run in the
/// background. A `Copy` handle.
#[derive(Clone, Copy)]
pub struct UseWallet {
    wallet: Signal<Wallet>,
    state: Signal<WalletState>,
    error: Signal<Option<Web3Error>>,
}

/// The wallet's state and actions for this component. Re-renders it when
/// the status, accounts or chain change, or the session expires.
#[track_caller]
pub fn use_wallet() -> UseWallet {
    let wallet = use_wallet_handle();
    let hook = use_hook({
        let wallet = wallet.clone();
        move || {
            let state = Signal::new(WalletState::of(&wallet));
            let error = Signal::new(None);
            let handle = Signal::new(wallet.clone());
            // Each change reaches the UI thread, where the state is read
            // again. No task waits on the pool, so tests can settle.
            let (task, sender) = ui_channel(move |()| {
                let now = WalletState::of(&handle.with_peek(Wallet::clone));
                if state.with_peek(|s| *s != now) {
                    state.set(now);
                }
            });
            let watch = wallet.watch(move |_| sender.send(()));
            let watched = wallet.clone();
            task::on_cancel(task, move || watched.unwatch(watch));
            // A change between the first read and the watch.
            let now = WalletState::of(&wallet);
            if state.with_peek(|s| *s != now) {
                state.set(now);
            }
            UseWallet {
                wallet: handle,
                state,
                error,
            }
        }
    });
    // Coming back from a wallet app: connectors waiting for it can stop
    // if the user returned without answering (#49).
    let app = use_app_state();
    let seen = use_hook(move || std::rc::Rc::new(std::cell::Cell::new(app)));
    if seen.get() == AppState::Background && app == AppState::Active {
        wallet.app_resumed();
    }
    seen.set(app);
    hook
}

impl UseWallet {
    /// The whole state.
    pub fn state(&self) -> WalletState {
        self.state.get()
    }

    pub fn status(&self) -> Status {
        self.state.with(|s| s.status)
    }

    pub fn is_connected(&self) -> bool {
        self.status() == Status::Connected
    }

    pub fn session(&self) -> Option<Session> {
        self.state.with(|s| s.session.clone())
    }

    /// The session's accounts, or none.
    pub fn accounts(&self) -> Vec<AccountId> {
        self.state
            .with(|s| s.session.as_ref().map(|s| s.accounts.clone()))
            .unwrap_or_default()
    }

    /// The default account.
    pub fn account(&self) -> Option<AccountId> {
        self.state
            .with(|s| s.session.as_ref().and_then(|s| s.account().cloned()))
    }

    /// The current chain.
    pub fn chain(&self) -> Option<ChainId> {
        self.state
            .with(|s| s.session.as_ref().and_then(|s| s.chain().cloned()))
    }

    /// The error from the last connect, disconnect or chain switch, until
    /// the next one starts.
    pub fn error(&self) -> Option<Web3Error> {
        self.error.get()
    }

    /// The connectors to offer.
    pub fn connectors(&self) -> Vec<ConnectorInfo> {
        self.wallet.with_peek(Wallet::connectors)
    }

    /// The [`Wallet`] itself, for calls the hook doesn't cover.
    pub fn wallet(&self) -> Wallet {
        self.wallet.with_peek(Wallet::clone)
    }

    /// Connects with connector `connector` (an id from
    /// [`connectors`](Self::connectors)). Status goes to `Connecting`, then
    /// `Connected`, or back to `Disconnected` with [`error`](Self::error)
    /// set.
    pub fn connect(&self, connector: &str, request: ConnectRequest) -> TaskHandle {
        self.run(self.wallet().connect(connector, request))
    }

    /// Ends the session.
    pub fn disconnect(&self) -> TaskHandle {
        self.run(self.wallet().disconnect())
    }

    /// Asks the wallet to move to `chain`.
    pub fn switch_chain(&self, chain: ChainId) -> TaskHandle {
        self.run(self.wallet().switch_chain(chain))
    }

    fn run<T: Send + 'static>(
        &self,
        future: impl Future<Output = Result<T, Web3Error>> + Send + 'static,
    ) -> TaskHandle {
        let error = self.error;
        if error.with_peek(Option::is_some) {
            error.set(None);
        }
        spawn_then(future, move |result| {
            if let Err(e) = result {
                error.set(Some(e));
            }
        })
    }
}

/// The current chain and a way to change it.
#[derive(Clone, Copy)]
pub struct UseChain {
    wallet: UseWallet,
}

impl UseChain {
    /// The current chain, if connected.
    pub fn get(&self) -> Option<ChainId> {
        self.wallet.chain()
    }

    /// Asks the wallet to move to `chain`; [`error`](Self::error) says if
    /// it couldn't.
    pub fn switch_chain(&self, chain: ChainId) -> TaskHandle {
        self.wallet.switch_chain(chain)
    }

    pub fn error(&self) -> Option<Web3Error> {
        self.wallet.error()
    }
}

/// The current chain, re-rendering the component when it changes.
#[track_caller]
pub fn use_chain() -> UseChain {
    UseChain {
        wallet: use_wallet(),
    }
}

// ---------------------------------------------------------------------------
// Balances (#39)

/// What to read a balance of.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asset {
    /// The chain's own currency: ETH, SOL, XLM.
    Native,
    /// A token: an ERC-20 contract, an SPL mint, a Stellar `CODE:ISSUER`.
    Token(String),
}

/// An amount of an asset. `amount` is in base units (wei, lamports,
/// stroops) as a decimal string, since many are too big for a `u64`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Balance {
    pub amount: String,
    pub decimals: u8,
    pub symbol: String,
}

impl Balance {
    /// The amount in whole units with at most `places` decimals, rounded
    /// down: `1234500000000000000` wei with 18 decimals is `1.2345`.
    ///
    /// ```
    /// use nilk_web3::hooks::Balance;
    /// let b = Balance { amount: "1234500000000000000".into(), decimals: 18, symbol: "ETH".into() };
    /// assert_eq!(b.format(4), "1.2345");
    /// assert_eq!(b.format(2), "1.23");
    /// assert_eq!(b.to_string(), "1.2345 ETH");
    /// ```
    pub fn format(&self, places: usize) -> String {
        let digits = self.amount.trim_start_matches('0');
        let decimals = self.decimals as usize;
        let padded = format!("{digits:0>width$}", width = decimals + 1);
        let (whole, fraction) = padded.split_at(padded.len() - decimals);
        let fraction = fraction[..places.min(decimals)].trim_end_matches('0');
        if fraction.is_empty() {
            whole.to_owned()
        } else {
            format!("{whole}.{fraction}")
        }
    }
}

impl std::fmt::Display for Balance {
    /// With up to 6 decimals and the symbol.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.format(6), self.symbol)
    }
}

/// Reads balances for one chain family, from an RPC node or an indexer.
/// The chain crates register one each with [`register_balance_source`].
pub trait BalanceSource: Send + Sync + 'static {
    fn balance(
        &self,
        account: AccountId,
        asset: Asset,
    ) -> BoxFuture<'_, Result<Balance, Web3Error>>;
}

fn balance_sources() -> &'static RwLock<HashMap<String, Arc<dyn BalanceSource>>> {
    static SOURCES: OnceLock<RwLock<HashMap<String, Arc<dyn BalanceSource>>>> = OnceLock::new();
    SOURCES.get_or_init(Default::default)
}

/// Makes `source` the way to read balances on `namespace` (`eip155`,
/// `solana`, `stellar`), replacing any before it.
pub fn register_balance_source(namespace: &str, source: impl BalanceSource) {
    balance_sources()
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(namespace.to_owned(), Arc::new(source));
}

/// Reads the balance of `asset` held by `account`, now.
pub fn balance(
    account: AccountId,
    asset: Asset,
) -> impl Future<Output = Result<Balance, Web3Error>> + Send + 'static {
    let source = balance_sources()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(account.namespace())
        .cloned();
    async move {
        let source = source.ok_or_else(|| Web3Error::UnsupportedChain(account.chain().clone()))?;
        source.balance(account, asset).await
    }
}

/// The balance of `asset` held by `account`, loaded in the background.
/// It loads again when `account` or `asset` change (pass
/// `wallet.account()` to follow the wallet), and on
/// [`Resource::refetch`]. With no account it fails with
/// [`Web3Error::NotConnected`].
#[track_caller]
pub fn use_balance(account: Option<AccountId>, asset: Asset) -> Resource<Balance, Web3Error> {
    use_resource((account, asset), |(account, asset)| async move {
        let account = account.ok_or(Web3Error::NotConnected)?;
        balance(account, asset).await
    })
}

// ---------------------------------------------------------------------------
// Signing (#39)

/// Where a sign request is.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum SignStatus<T> {
    #[default]
    Idle,
    /// Sent; waiting for the user to answer in the wallet.
    AwaitingWallet,
    Done(T),
    Failed(Web3Error),
}

/// A request to sign, for a component: start it from a press or tap and
/// read its [`status`](Self::status). `T` is what a successful request
/// gives: a signature for [`use_sign_message`], a transaction hash for
/// [`use_send_transaction`].
///
/// Every method that starts a request checks [`UserAction::current`]:
/// called anywhere but in a press, tap or submit handler, it doesn't
/// reach the wallet and the status becomes
/// `Failed(Web3Error::NoUserAction)`.
pub struct UseSign<T: 'static> {
    wallet: UseWallet,
    status: Signal<SignStatus<T>>,
    task: Signal<Option<TaskHandle>>,
}

impl<T> Clone for UseSign<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for UseSign<T> {}

impl<T: Clone + Send + 'static> UseSign<T> {
    pub fn status(&self) -> SignStatus<T> {
        self.status.get()
    }

    /// Whether the wallet is still to answer.
    pub fn pending(&self) -> bool {
        self.status
            .with(|s| matches!(s, SignStatus::AwaitingWallet))
    }

    /// The result, once there is one.
    pub fn value(&self) -> Option<T> {
        self.status.with(|s| match s {
            SignStatus::Done(v) => Some(v.clone()),
            _ => None,
        })
    }

    pub fn error(&self) -> Option<Web3Error> {
        self.status.with(|s| match s {
            SignStatus::Failed(e) => Some(e.clone()),
            _ => None,
        })
    }

    /// Back to `Idle`, dropping a request in flight (the wallet may still
    /// show it).
    pub fn reset(&self) {
        if let Some(task) = self.task.with_peek(|t| *t) {
            task.cancel();
        }
        self.task.set(None);
        self.status.set(SignStatus::Idle);
    }

    /// Sends `request`, now: see the type's docs on the user action.
    fn start(
        &self,
        request: Result<SignRequest, Web3Error>,
        done: fn(SignResponse) -> Result<T, Web3Error>,
    ) {
        let Some(action) = self.action() else { return };
        let request = match request {
            Ok(request) => request,
            Err(e) => {
                self.status.set(SignStatus::Failed(e));
                return;
            }
        };
        let future = self.wallet.wallet().sign(action, request);
        self.run(future, done);
    }

    /// Like `start`, for a request made from the chain first (see
    /// [`Wallet::sign_after`]).
    fn start_after(
        &self,
        prepare: impl Future<Output = Result<SignRequest, Web3Error>> + Send + 'static,
        done: fn(SignResponse) -> Result<T, Web3Error>,
    ) {
        let Some(action) = self.action() else { return };
        let future = self.wallet.wallet().sign_after(action, prepare);
        self.run(future, done);
    }

    /// The user action being handled, or `Failed(NoUserAction)`.
    fn action(&self) -> Option<UserAction> {
        let action = UserAction::current();
        if action.is_none() {
            nilk::log::warn!("nilk-web3: a sign request was made outside a press or tap; ignored");
            self.status.set(SignStatus::Failed(Web3Error::NoUserAction));
        }
        action
    }

    fn run(
        &self,
        future: impl Future<Output = Result<SignResponse, Web3Error>> + Send + 'static,
        done: fn(SignResponse) -> Result<T, Web3Error>,
    ) {
        if let Some(task) = self.task.with_peek(|t| *t) {
            task.cancel();
        }
        let status = self.status;
        status.set(SignStatus::AwaitingWallet);
        let task = spawn_then(future, move |result| {
            status.set(match result.and_then(done) {
                Ok(value) => SignStatus::Done(value),
                Err(e) => SignStatus::Failed(e),
            });
        });
        self.task.set(Some(task));
    }

    fn default_account(&self) -> Result<AccountId, Web3Error> {
        self.wallet
            .wallet()
            .account()
            .ok_or(Web3Error::NotConnected)
    }
}

#[track_caller]
fn use_sign<T: 'static>() -> UseSign<T> {
    let wallet = use_wallet();
    use_hook(move || UseSign {
        wallet,
        status: Signal::new(SignStatus::Idle),
        task: Signal::new(None),
    })
}

/// Signs messages: [`UseSign::sign`] from a press or tap, then read the
/// signature from [`UseSign::value`].
#[track_caller]
pub fn use_sign_message() -> UseSign<Vec<u8>> {
    use_sign()
}

impl UseSign<Vec<u8>> {
    /// Asks the wallet to sign `message` with the default account. Call
    /// it in a press or tap handler.
    pub fn sign(&self, message: impl Into<String>) {
        let message = message.into().into_bytes();
        self.sign_bytes_as(self.default_account(), message);
    }

    /// Asks the wallet to sign `message` with `account`.
    pub fn sign_as(&self, account: AccountId, message: impl Into<Vec<u8>>) {
        self.sign_bytes_as(Ok(account), message.into());
    }

    /// Asks the wallet to sign EIP-712 typed data with the default account.
    pub fn sign_typed_data(&self, data: serde_json::Value) {
        let request = self
            .default_account()
            .map(|account| SignRequest::TypedData { account, data });
        self.start(request, signature);
    }

    fn sign_bytes_as(&self, account: Result<AccountId, Web3Error>, message: Vec<u8>) {
        let request = account.map(|account| SignRequest::Message { account, message });
        self.start(request, signature);
    }
}

fn signature(response: SignResponse) -> Result<Vec<u8>, Web3Error> {
    match response {
        SignResponse::Signature(signature) => Ok(signature),
        other => Err(unexpected(other)),
    }
}

/// Sends transactions: [`UseSign::send`] from a press or tap, then read
/// the hash from [`UseSign::value`].
#[track_caller]
pub fn use_send_transaction() -> UseSign<String> {
    use_sign()
}

impl UseSign<String> {
    /// Asks the wallet to sign and send `transaction` from the default
    /// account. Call it in a press or tap handler.
    pub fn send(&self, transaction: TransactionPayload) {
        let account = self.default_account();
        self.send_from_result(account, transaction);
    }

    /// The same, from `account`.
    pub fn send_from(&self, account: AccountId, transaction: TransactionPayload) {
        self.send_from_result(Ok(account), transaction);
    }

    /// Sends the transaction `prepare` makes (with data from the chain: a
    /// nonce, fees, a recent blockhash), such as
    /// `nilk_evm::prepare_transaction(..)`. The user action is checked
    /// now, before `prepare` runs. Call it in a press or tap handler.
    pub fn send_with(
        &self,
        prepare: impl Future<Output = Result<SignRequest, Web3Error>> + Send + 'static,
    ) {
        self.start_after(prepare, transaction_hash);
    }

    fn send_from_result(
        &self,
        account: Result<AccountId, Web3Error>,
        transaction: TransactionPayload,
    ) {
        let request = account.map(|account| SignRequest::Transaction {
            account,
            transaction,
            send: true,
        });
        self.start(request, transaction_hash);
    }
}

fn transaction_hash(response: SignResponse) -> Result<String, Web3Error> {
    match response {
        SignResponse::TransactionHash(hash) => Ok(hash),
        other => Err(unexpected(other)),
    }
}

/// An answer of the wrong kind, without its content (which may be a
/// signed transaction).
fn unexpected(response: SignResponse) -> Web3Error {
    let kind = match response {
        SignResponse::Signature(_) => "a signature",
        SignResponse::TransactionHash(_) => "a transaction hash",
        SignResponse::SignedTransaction(_) => "a signed transaction",
        SignResponse::Raw(_) => "a raw response",
    };
    Web3Error::Other(format!("the wallet answered with {kind}"))
}
