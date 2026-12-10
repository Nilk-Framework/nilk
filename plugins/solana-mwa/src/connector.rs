//! [`SolanaMwa`]: the [`Connector`] over an [`MwaBackend`].

use std::sync::{Arc, Mutex, MutexGuard};

use nilk::plugin::{Bytes, PluginError};
use nilk_web3::address::solana;
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    AccountId, ChainId, ConnectRequest, Connector, EventHub, Namespace, Peer, Session, SignRequest,
    SignResponse, TransactionPayload, WalletEvent, WalletEvents, Web3Config, Web3Error,
};

use crate::backend::{
    AuthToken, Authorization, AuthorizeArgs, DeauthorizeArgs, Identity, MwaBackend, SignArgs,
};
use crate::chain::{account_from_key, key_of, mwa_chain};
use crate::error::{code, map_error};
use crate::native::NativeBackend;
use crate::store::{SecureTokenStore, StoredAuth, TokenStore};

/// The id of the [`SolanaMwa`] connector.
pub const CONNECTOR_ID: &str = "solana-mwa";

/// A [`Connector`] with id `"solana-mwa"`, for Solana wallet apps on
/// Android (Phantom, Solflare, ...) through Mobile Wallet Adapter.
///
/// Each connect and each signature opens the wallet app. The wallet's
/// auth token is kept in `nilk-secure-storage`, so a later connect to the
/// same cluster can skip the prompt; [`disconnect`](Connector::disconnect)
/// forgets it.
#[derive(Clone)]
pub struct SolanaMwa {
    inner: Arc<Inner>,
}

struct Inner {
    backend: Arc<dyn MwaBackend>,
    store: Arc<dyn TokenStore>,
    identity: Mutex<Option<Identity>>,
    hub: EventHub,
    live: Mutex<Option<Live>>,
}

/// The authorization of the live session.
struct Live {
    token: AuthToken,
    chain: ChainId,
    accounts: Vec<AccountId>,
}

impl Default for SolanaMwa {
    fn default() -> SolanaMwa {
        SolanaMwa::new()
    }
}

impl SolanaMwa {
    /// The connector over the native plugin, keeping the auth token in
    /// secure storage.
    pub fn new() -> SolanaMwa {
        SolanaMwa::with_backend(NativeBackend, SecureTokenStore)
    }

    /// The connector over another backend and token store (fakes, in
    /// tests).
    pub fn with_backend(backend: impl MwaBackend, store: impl TokenStore) -> SolanaMwa {
        SolanaMwa {
            inner: Arc::new(Inner {
                backend: Arc::new(backend),
                store: Arc::new(store),
                identity: Mutex::new(None),
                hub: EventHub::new(),
                live: Mutex::new(None),
            }),
        }
    }

    /// Sets how the wallet shows the app. Without it, the identity comes
    /// from the installed [`Web3Config`] (see [`identity_from`]).
    pub fn set_identity(&self, identity: Identity) {
        *lock(&self.inner.identity) = Some(identity);
    }

    /// Whether a Mobile Wallet Adapter wallet is installed. `false` on
    /// platforms without MWA.
    pub fn is_available(&self) -> BoxFuture<'_, Result<bool, Web3Error>> {
        let call = self.inner.backend.available();
        Box::pin(async move {
            match call.await {
                Ok(available) => Ok(available),
                Err(e) if is_unsupported(&e) => Ok(false),
                Err(e) => Err(map_error(e, &ChainId::SOLANA)),
            }
        })
    }

    /// Asks the wallet to revoke the token (opening the wallet app), then
    /// forgets it and ends the session. Call it from a press, before
    /// [`Wallet::disconnect`](nilk_web3::Wallet::disconnect), when the
    /// app should lose its access in the wallet too.
    pub fn deauthorize(&self) -> BoxFuture<'_, Result<(), Web3Error>> {
        Box::pin(async move {
            let live = lock(&self.inner.live).take();
            let (token, chain) = match live {
                Some(live) => (Some(live.token), live.chain),
                None => (
                    self.inner
                        .store
                        .load()
                        .await
                        .ok()
                        .flatten()
                        .map(|s| s.auth_token),
                    ChainId::SOLANA,
                ),
            };
            self.forget().await;
            let Some(token) = token else {
                return Ok(());
            };
            self.inner.hub.send(WalletEvent::Disconnected {
                reason: Some("the app's authorization was revoked".into()),
            });
            self.inner
                .backend
                .deauthorize(DeauthorizeArgs { auth_token: token })
                .await
                .map_err(|e| map_error(e, &chain))
        })
    }

    fn identity(&self) -> Identity {
        if let Some(identity) = lock(&self.inner.identity).clone() {
            return identity;
        }
        Web3Config::get().map(identity_from).unwrap_or_default()
    }

    /// Removes the kept token.
    async fn forget(&self) {
        if let Err(e) = self.inner.store.clear().await {
            nilk::log::warn!("nilk-solana-mwa: could not remove the kept authorization: {e}");
        }
    }

    /// Keeps `token` for `chain`.
    async fn keep(&self, chain: &ChainId, token: &AuthToken) {
        let stored = StoredAuth {
            auth_token: token.clone(),
            chain: chain.to_string(),
        };
        if let Err(e) = self.inner.store.save(stored).await {
            nilk::log::warn!("nilk-solana-mwa: could not keep the authorization: {e}");
        }
    }

    /// Records `auth` as the live authorization, and the session for it.
    async fn adopt(&self, chain: &ChainId, auth: Authorization) -> Result<Session, Web3Error> {
        let accounts = accounts_of(chain, &auth)?;
        self.keep(chain, &auth.auth_token).await;
        let session = session(chain, &accounts, &auth);
        *lock(&self.inner.live) = Some(Live {
            token: auth.auth_token,
            chain: chain.clone(),
            accounts,
        });
        Ok(session)
    }

    /// Takes in the authorization a sign call ran under: a token that may
    /// be new, and accounts that may have changed.
    async fn refresh(&self, chain: &ChainId, auth: Authorization) {
        let Ok(accounts) = accounts_of(chain, &auth) else {
            return;
        };
        let (token_changed, accounts_changed) = {
            let mut live = lock(&self.inner.live);
            let Some(live) = live.as_mut().filter(|l| l.chain == *chain) else {
                return;
            };
            let token_changed = live.token != auth.auth_token;
            let accounts_changed = live.accounts != accounts;
            live.token = auth.auth_token.clone();
            live.accounts = accounts.clone();
            (token_changed, accounts_changed)
        };
        if token_changed {
            self.keep(chain, &auth.auth_token).await;
        }
        if accounts_changed {
            self.inner.hub.send(WalletEvent::AccountsChanged(accounts));
        }
    }

    /// The wallet stopped accepting the token: forget it and end the
    /// session.
    async fn revoked(&self) {
        lock(&self.inner.live).take();
        self.forget().await;
        self.inner.hub.send(WalletEvent::Disconnected {
            reason: Some("the wallet no longer accepts this app's authorization".into()),
        });
    }

    async fn authorize(
        &self,
        chain: &ChainId,
        mwa: &str,
        token: Option<AuthToken>,
    ) -> Result<Authorization, PluginError> {
        self.inner
            .backend
            .authorize(AuthorizeArgs {
                identity: self.identity(),
                chain: mwa.to_owned(),
                auth_token: token,
            })
            .await
            .inspect_err(|e| {
                nilk::log::debug!("nilk-solana-mwa: authorize on {chain} failed: {}", e.code);
            })
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn is_unsupported(e: &PluginError) -> bool {
    matches!(
        e.code.as_str(),
        code::UNSUPPORTED | PluginError::UNIMPLEMENTED | PluginError::NO_PLATFORM
    )
}

/// How the wallet shows the app, from `config`: its name, its URL when
/// absolute, and its icon made relative to that URL (MWA takes only a
/// relative icon). An icon elsewhere is left out.
pub fn identity_from(config: &Web3Config) -> Identity {
    let uri = config.url.clone().filter(|u| is_absolute(u));
    let icon = config
        .icon
        .as_deref()
        .and_then(|icon| relative_icon(icon, uri.as_deref()));
    Identity {
        uri,
        icon,
        name: Some(config.name.clone()),
    }
}

fn is_absolute(uri: &str) -> bool {
    uri.split_once("://")
        .is_some_and(|(scheme, rest)| !scheme.is_empty() && !rest.is_empty())
}

fn relative_icon(icon: &str, uri: Option<&str>) -> Option<String> {
    if !icon.contains("://") {
        return Some(icon.to_owned()).filter(|i| !i.is_empty());
    }
    let base = uri?.trim_end_matches('/');
    icon.strip_prefix(base)
        .filter(|rest| rest.starts_with('/') && rest.len() > 1)
        .map(str::to_owned)
}

/// The cluster to authorize for `request`, as a CAIP-2 id and an MWA
/// chain. MWA authorizes one cluster at a time.
pub fn connect_chain(request: &ConnectRequest) -> Result<(ChainId, &'static str), Web3Error> {
    if let Some(other) = request
        .chains
        .iter()
        .find(|c| c.namespace() != Namespace::SOLANA)
    {
        return Err(Web3Error::UnsupportedChain(other.clone()));
    }
    let chain = match request.chains.as_slice() {
        [chain] => chain,
        [] => return Err(Web3Error::InvalidRequest("no chains to connect to".into())),
        _ => {
            return Err(Web3Error::InvalidRequest(
                "Mobile Wallet Adapter authorizes one Solana cluster at a time".into(),
            ));
        }
    };
    let mwa = mwa_chain(chain).ok_or_else(|| Web3Error::UnsupportedChain(chain.clone()))?;
    Ok((chain.clone(), mwa))
}

fn accounts_of(chain: &ChainId, auth: &Authorization) -> Result<Vec<AccountId>, Web3Error> {
    if auth.accounts.is_empty() {
        return Err(Web3Error::Other("the wallet authorized no accounts".into()));
    }
    auth.accounts
        .iter()
        .map(|a| account_from_key(chain, &a.public_key.0))
        .collect()
}

fn session(chain: &ChainId, accounts: &[AccountId], auth: &Authorization) -> Session {
    let peer = auth.wallet_uri_base.as_ref().map(|base| Peer {
        name: host(base).to_owned(),
        url: Some(base.clone()),
        icon: auth.wallet_icon.clone(),
    });
    Session {
        id: format!("{CONNECTOR_ID}:{}", accounts[0].address()),
        connector: CONNECTOR_ID.to_owned(),
        accounts: accounts.to_vec(),
        chains: vec![chain.clone()],
        expiry: None,
        peer,
    }
}

fn host(uri: &str) -> &str {
    let rest = uri.split_once("://").map_or(uri, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

/// Which sign call a [`SignRequest`] becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOp {
    /// `sign_messages`.
    Messages,
    /// `sign_transactions`.
    Transactions,
    /// `sign_and_send_transactions`.
    AndSend,
}

/// A [`SignRequest`] as a sign call: which one, and its payloads and
/// signing addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignPlan {
    pub op: SignOp,
    pub payloads: Vec<Bytes>,
    pub addresses: Vec<Bytes>,
}

/// The sign call for `request`.
pub fn plan(request: &SignRequest) -> Result<SignPlan, Web3Error> {
    if request.chain().namespace() != Namespace::SOLANA {
        return Err(Web3Error::UnsupportedChain(request.chain().clone()));
    }
    match request {
        SignRequest::Message { account, message } => {
            if message.is_empty() {
                return Err(Web3Error::InvalidRequest("the message is empty".into()));
            }
            Ok(SignPlan {
                op: SignOp::Messages,
                payloads: vec![Bytes(message.clone())],
                addresses: vec![Bytes(key_of(account)?.to_vec())],
            })
        }
        SignRequest::Transaction {
            transaction: TransactionPayload::Bytes(tx),
            send,
            ..
        } => {
            if tx.is_empty() {
                return Err(Web3Error::InvalidRequest("the transaction is empty".into()));
            }
            Ok(SignPlan {
                op: if *send {
                    SignOp::AndSend
                } else {
                    SignOp::Transactions
                },
                payloads: vec![Bytes(tx.clone())],
                addresses: Vec::new(),
            })
        }
        SignRequest::Transaction { .. } => Err(Web3Error::InvalidRequest(
            "Solana transactions are serialized bytes, not JSON".into(),
        )),
        SignRequest::TypedData { .. } => Err(Web3Error::UnsupportedMethod("typed data".into())),
        SignRequest::Raw { method, .. } => Err(Web3Error::UnsupportedMethod(method.clone())),
        _ => Err(Web3Error::UnsupportedMethod("this request".into())),
    }
}

/// The [`SignResponse`] for what an `op` call answered.
pub fn read(op: SignOp, payloads: Vec<Bytes>) -> Result<SignResponse, Web3Error> {
    let first = payloads
        .into_iter()
        .next()
        .filter(|p| !p.0.is_empty())
        .ok_or_else(|| Web3Error::Other("the wallet answered with nothing".into()))?;
    Ok(match op {
        SignOp::Messages => SignResponse::Signature(first.0),
        SignOp::Transactions => SignResponse::SignedTransaction(first.0),
        SignOp::AndSend => SignResponse::TransactionHash(solana::encode_base58(&first.0)),
    })
}

impl Connector for SolanaMwa {
    fn id(&self) -> &str {
        CONNECTOR_ID
    }

    fn name(&self) -> &str {
        "Solana Mobile Wallet Adapter"
    }

    fn namespaces(&self) -> Vec<Namespace> {
        vec![Namespace::new(Namespace::SOLANA).expect("valid namespace")]
    }

    fn connect(&self, request: ConnectRequest) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            let (chain, mwa) = connect_chain(&request)?;
            let chain_id = chain.to_string();
            let stored = match self.inner.store.load().await {
                Ok(stored) => stored.filter(|s| s.chain == chain_id),
                Err(e) => {
                    nilk::log::warn!("nilk-solana-mwa: could not read the kept authorization: {e}");
                    None
                }
            };
            let had_token = stored.is_some();
            let auth = match self
                .authorize(&chain, mwa, stored.map(|s| s.auth_token))
                .await
            {
                Ok(auth) => auth,
                // The kept token is no good: forget it and ask afresh.
                Err(e) if had_token && e.code == code::AUTH_FAILED => {
                    self.forget().await;
                    self.authorize(&chain, mwa, None)
                        .await
                        .map_err(|e| map_error(e, &chain))?
                }
                Err(e) => return Err(map_error(e, &chain)),
            };
            self.adopt(&chain, auth).await
        })
    }

    fn disconnect(&self, _session: Session) -> BoxFuture<'_, Result<(), Web3Error>> {
        // Forgets the token without opening the wallet app: Wallet::connect
        // disconnects first, outside any press. `deauthorize` revokes it in
        // the wallet too.
        Box::pin(async move {
            lock(&self.inner.live).take();
            self.forget().await;
            Ok(())
        })
    }

    fn request(
        &self,
        _session: Session,
        request: SignRequest,
    ) -> BoxFuture<'_, Result<SignResponse, Web3Error>> {
        Box::pin(async move {
            let plan = plan(&request)?;
            let (token, chain) = {
                let live = lock(&self.inner.live);
                let live = live.as_ref().ok_or(Web3Error::NotConnected)?;
                (live.token.clone(), live.chain.clone())
            };
            if *request.chain() != chain {
                return Err(Web3Error::UnsupportedChain(request.chain().clone()));
            }
            let mwa =
                mwa_chain(&chain).ok_or_else(|| Web3Error::UnsupportedChain(chain.clone()))?;
            let args = SignArgs {
                auth: AuthorizeArgs {
                    identity: self.identity(),
                    chain: mwa.to_owned(),
                    auth_token: Some(token),
                },
                payloads: plan.payloads,
                addresses: plan.addresses,
            };
            let backend = &self.inner.backend;
            let result = match plan.op {
                SignOp::Messages => backend.sign_messages(args).await,
                SignOp::Transactions => backend.sign_transactions(args).await,
                SignOp::AndSend => backend.sign_and_send_transactions(args).await,
            };
            let signed = match result {
                Ok(signed) => signed,
                Err(e) if e.code == code::AUTH_FAILED => {
                    self.revoked().await;
                    return Err(Web3Error::SessionExpired);
                }
                Err(e) => return Err(map_error(e, &chain)),
            };
            self.refresh(&chain, signed.auth).await;
            read(plan.op, signed.payloads)
        })
    }

    fn switch_chain(
        &self,
        session: Session,
        chain: ChainId,
    ) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            if session.chain() == Some(&chain) {
                Ok(session)
            } else {
                // Another cluster needs a new authorization: connect again.
                Err(Web3Error::UnsupportedMethod("switch_chain".into()))
            }
        })
    }

    fn events(&self) -> WalletEvents {
        self.inner.hub.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> AccountId {
        ChainId::SOLANA
            .account("11111111111111111111111111111112")
            .unwrap()
    }

    #[test]
    fn a_message_becomes_sign_messages() {
        let plan = plan(&SignRequest::message(account(), "hi")).unwrap();
        assert_eq!(plan.op, SignOp::Messages);
        assert_eq!(plan.payloads, [Bytes(b"hi".to_vec())]);
        let mut key = vec![0; 32];
        key[31] = 1;
        assert_eq!(plan.addresses, [Bytes(key)]);
    }

    #[test]
    fn transactions_sign_or_send() {
        let tx = |send| SignRequest::Transaction {
            account: account(),
            transaction: TransactionPayload::Bytes(vec![1, 2, 3]),
            send,
        };
        assert_eq!(plan(&tx(false)).unwrap().op, SignOp::Transactions);
        let send = plan(&tx(true)).unwrap();
        assert_eq!(send.op, SignOp::AndSend);
        assert_eq!(send.payloads, [Bytes(vec![1, 2, 3])]);
        assert!(send.addresses.is_empty());
    }

    #[test]
    fn refuses_what_mwa_cannot_sign() {
        let json = SignRequest::Transaction {
            account: account(),
            transaction: TransactionPayload::Json(serde_json::json!({})),
            send: true,
        };
        assert_eq!(plan(&json).unwrap_err().code(), Web3Error::INVALID_REQUEST);
        let typed = SignRequest::TypedData {
            account: account(),
            data: serde_json::json!({}),
        };
        assert_eq!(
            plan(&typed).unwrap_err().code(),
            Web3Error::UNSUPPORTED_METHOD
        );
        let empty = SignRequest::message(account(), "");
        assert_eq!(plan(&empty).unwrap_err().code(), Web3Error::INVALID_REQUEST);
        let evm: AccountId = "eip155:1:0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed"
            .parse()
            .unwrap();
        assert_eq!(
            plan(&SignRequest::message(evm, "hi")).unwrap_err(),
            Web3Error::UnsupportedChain(ChainId::ETHEREUM)
        );
    }

    #[test]
    fn reads_answers() {
        assert_eq!(
            read(SignOp::Messages, vec![Bytes(vec![9; 64])]).unwrap(),
            SignResponse::Signature(vec![9; 64])
        );
        assert_eq!(
            read(SignOp::Transactions, vec![Bytes(vec![7; 10])]).unwrap(),
            SignResponse::SignedTransaction(vec![7; 10])
        );
        assert_eq!(
            read(SignOp::AndSend, vec![Bytes(vec![0; 64])]).unwrap(),
            SignResponse::TransactionHash("1".repeat(64))
        );
        assert!(read(SignOp::Messages, Vec::new()).is_err());
    }

    #[test]
    fn picks_one_solana_cluster() {
        let (chain, mwa) = connect_chain(&ConnectRequest::new([ChainId::SOLANA_DEVNET])).unwrap();
        assert_eq!((chain, mwa), (ChainId::SOLANA_DEVNET, "solana:devnet"));
        assert_eq!(
            connect_chain(&ConnectRequest::new([ChainId::SOLANA, ChainId::ETHEREUM])).unwrap_err(),
            Web3Error::UnsupportedChain(ChainId::ETHEREUM)
        );
        assert_eq!(
            connect_chain(&ConnectRequest::new([
                ChainId::SOLANA,
                ChainId::SOLANA_DEVNET
            ]))
            .unwrap_err()
            .code(),
            Web3Error::INVALID_REQUEST
        );
        let localnet = ChainId::new("solana", "local").unwrap();
        assert_eq!(
            connect_chain(&ConnectRequest::new([localnet.clone()])).unwrap_err(),
            Web3Error::UnsupportedChain(localnet)
        );
    }

    #[test]
    fn identity_takes_a_relative_icon() {
        let config = Web3Config::new("Example", "example")
            .url("https://example.com")
            .icon("https://example.com/icon.png");
        assert_eq!(
            identity_from(&config),
            Identity {
                uri: Some("https://example.com".into()),
                icon: Some("/icon.png".into()),
                name: Some("Example".into()),
            }
        );
        let elsewhere = Web3Config::new("Example", "example")
            .url("https://example.com")
            .icon("https://cdn.example.net/icon.png");
        assert_eq!(identity_from(&elsewhere).icon, None);
        let relative = Web3Config::new("Example", "example").icon("favicon.ico");
        let identity = identity_from(&relative);
        assert_eq!(identity.icon.as_deref(), Some("favicon.ico"));
        assert_eq!(identity.uri, None);
        let not_absolute = Web3Config::new("Example", "example").url("example.com");
        assert_eq!(identity_from(&not_absolute).uri, None);
    }

    #[test]
    fn peers_are_named_by_host() {
        assert_eq!(host("https://phantom.app/ul/v1"), "phantom.app");
        assert_eq!(host("https://solflare.com"), "solflare.com");
    }
}
