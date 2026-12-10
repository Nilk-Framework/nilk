//! [`EmbeddedWallet`]: the [`Connector`] over keys kept on the device.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nilk_web3::rpc::JsonRpc;
use nilk_web3::wallet::BoxFuture;
use nilk_web3::{
    AccountId, ChainId, ConnectRequest, Connector, EventHub, Namespace, Peer, Secret, Session,
    SignRequest, SignResponse, TransactionPayload, WalletEvent, WalletEvents, Web3Error,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use zeroize::Zeroizing;

use crate::encoding::{base64, hex};
use crate::envelope::{self, Record};
use crate::keystore::{ChannelKeyStore, KeyStore, UnlockPrompt};
use crate::storage::{SecureStorage, Storage};
use crate::{derive, evm, mnemonic, solana, stellar};

/// The connector's id.
pub const ID: &str = "embedded";

/// Where the record is kept in [`Storage`].
const RECORD_KEY: &str = "nilk.embedded_wallet.v1";

/// The wallet's public addresses for one account index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addresses {
    /// The EVM address (EIP-55 checksummed), `m/44'/60'/0'/0/n`.
    pub evm: String,
    /// The Solana address, `m/44'/501'/n'/0'`.
    pub solana: String,
    /// The Stellar `G…` address, `m/44'/148'/n'`.
    pub stellar: String,
}

impl Addresses {
    /// The address for `chain`'s namespace, if the wallet serves it.
    pub fn for_chain(&self, chain: &ChainId) -> Option<&str> {
        match chain.namespace() {
            Namespace::EIP155 => Some(&self.evm),
            Namespace::SOLANA => Some(&self.solana),
            Namespace::STELLAR => Some(&self.stellar),
            _ => None,
        }
    }
}

/// An experimental wallet whose keys stay on the device, as a
/// [`Connector`] with id `"embedded"`.
///
/// The recovery phrase's entropy is encrypted with a data key, and the
/// data key is wrapped by a hardware key bound to the user's biometrics
/// or passcode. Every signature asks the user to unlock; nothing secret
/// stays in memory between signatures. See `docs/embedded-wallet-design.md`.
///
/// - [`connect`](Connector::connect) loads the wallet, or creates one if
///   there is none, and shares its accounts for the requested chains.
/// - [`request`](Connector::request) unlocks, signs and forgets the key.
/// - [`disconnect`](Connector::disconnect) ends the session; the wallet
///   stays on the device. [`delete`](Self::delete) removes it.
#[derive(Clone)]
pub struct EmbeddedWallet {
    inner: Arc<Inner>,
}

struct Inner {
    keys: Arc<dyn KeyStore>,
    storage: Arc<dyn Storage>,
    account_index: AtomicU32,
    prompt: Mutex<UnlockPrompt>,
    export_prompt: Mutex<UnlockPrompt>,
    rpc: Mutex<HashMap<ChainId, JsonRpc>>,
    hub: EventHub,
    session: Mutex<Option<Session>>,
    /// One unlock, create, import or delete at a time.
    busy: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for EmbeddedWallet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmbeddedWallet")
            .field("account_index", &self.account_index())
            .finish_non_exhaustive()
    }
}

impl Default for EmbeddedWallet {
    fn default() -> EmbeddedWallet {
        EmbeddedWallet::new()
    }
}

/// The result of signing, before any sending.
enum Signed {
    Done(SignResponse),
    SendEvm(Vec<u8>),
    SendSolana(Vec<u8>),
}

impl EmbeddedWallet {
    /// The wallet on this device: the hardware key through the plugin's
    /// native code, the record in nilk-secure-storage.
    pub fn new() -> EmbeddedWallet {
        EmbeddedWallet::with_stores(ChannelKeyStore::default(), SecureStorage)
    }

    /// A wallet over other stores (`MemoryKeyStore` and `MemoryStorage`
    /// in tests).
    pub fn with_stores(keys: impl KeyStore, storage: impl Storage) -> EmbeddedWallet {
        EmbeddedWallet {
            inner: Arc::new(Inner {
                keys: Arc::new(keys),
                storage: Arc::new(storage),
                account_index: AtomicU32::new(0),
                prompt: Mutex::new(UnlockPrompt::default()),
                export_prompt: Mutex::new(UnlockPrompt {
                    title: "Show your recovery phrase".into(),
                    subtitle: Some("Anyone who sees it can take your funds".into()),
                    cancel: "Cancel".into(),
                }),
                rpc: Mutex::new(HashMap::new()),
                hub: EventHub::new(),
                session: Mutex::new(None),
                busy: tokio::sync::Mutex::new(()),
            }),
        }
    }

    /// The account index `n` in each chain's path (0 by default). Takes
    /// effect at the next connect.
    pub fn set_account_index(&self, n: u32) {
        self.inner.account_index.store(n, Ordering::SeqCst);
    }

    /// The account index in use.
    pub fn account_index(&self) -> u32 {
        self.inner.account_index.load(Ordering::SeqCst)
    }

    /// The text of the prompt shown for each signature.
    pub fn set_prompt(&self, prompt: UnlockPrompt) {
        *lock(&self.inner.prompt) = prompt;
    }

    /// The text of the prompt shown before the recovery phrase.
    pub fn set_export_prompt(&self, prompt: UnlockPrompt) {
        *lock(&self.inner.export_prompt) = prompt;
    }

    /// The JSON-RPC endpoint for `chain`, used to send transactions signed
    /// with `send: true` (EVM and Solana). Without one, such requests fail.
    pub fn set_rpc_url(&self, chain: ChainId, url: impl Into<String>) {
        self.set_rpc(chain, JsonRpc::new(url));
    }

    /// The same, with a client (over a mock transport, in tests).
    pub fn set_rpc(&self, chain: ChainId, rpc: JsonRpc) {
        lock(&self.inner.rpc).insert(chain, rpc);
    }

    /// Whether a wallet is stored on this device.
    pub fn exists(&self) -> BoxFuture<'_, Result<bool, Web3Error>> {
        Box::pin(async move { Ok(self.load().await?.is_some()) })
    }

    /// The addresses of the current account index, if a wallet exists and
    /// they were derived already (no unlock needed).
    pub fn addresses(&self) -> BoxFuture<'_, Result<Option<Addresses>, Web3Error>> {
        Box::pin(async move {
            let index = self.account_index();
            Ok(self
                .load()
                .await?
                .and_then(|r| r.addresses.get(&index).cloned()))
        })
    }

    /// Makes a new wallet (24 words). Fails if one exists: delete it
    /// first. The user is asked to unlock once (Android), to wrap the key.
    pub fn create(&self) -> BoxFuture<'_, Result<Addresses, Web3Error>> {
        Box::pin(async move {
            let _busy = self.inner.busy.lock().await;
            self.refuse_existing().await?;
            let entropy = mnemonic::generate_entropy()?;
            self.store_new(&entropy).await
        })
    }

    /// Restores a wallet from its BIP-39 recovery phrase (English, 12 to
    /// 24 words, checksum checked). Fails if one exists: delete it first.
    pub fn import(&self, phrase: Secret<String>) -> BoxFuture<'_, Result<Addresses, Web3Error>> {
        Box::pin(async move {
            let _busy = self.inner.busy.lock().await;
            self.refuse_existing().await?;
            let entropy = mnemonic::phrase_to_entropy(phrase.expose_secret())?;
            drop(phrase);
            self.store_new(&entropy).await
        })
    }

    /// The recovery phrase, after a fresh unlock with the export prompt.
    /// Show it only on a screen with [`secure_screen`](crate::secure_screen)
    /// on, and drop it as soon as the user is done.
    pub fn export_mnemonic(&self) -> BoxFuture<'_, Result<Secret<String>, Web3Error>> {
        Box::pin(async move {
            let _busy = self.inner.busy.lock().await;
            let prompt = lock(&self.inner.export_prompt).clone();
            let entropy = self.unlock(prompt).await?;
            let phrase = mnemonic::entropy_to_phrase(&entropy)?;
            Ok(Secret::new(String::clone(&phrase)))
        })
    }

    /// Deletes the wallet from this device: the record and the hardware
    /// key. Without the recovery phrase the funds are lost.
    pub fn delete(&self) -> BoxFuture<'_, Result<(), Web3Error>> {
        Box::pin(async move {
            let _busy = self.inner.busy.lock().await;
            self.inner.storage.remove(RECORD_KEY.into()).await?;
            self.inner.keys.delete_key().await?;
            if lock(&self.inner.session).take().is_some() {
                self.inner.hub.send(WalletEvent::Disconnected {
                    reason: Some("the embedded wallet was deleted".into()),
                });
            }
            Ok(())
        })
    }

    // -----------------------------------------------------------------------

    async fn load(&self) -> Result<Option<Record>, Web3Error> {
        match self.inner.storage.get(RECORD_KEY.into()).await? {
            Some(bytes) => Record::from_bytes(&bytes).map(Some),
            None => Ok(None),
        }
    }

    async fn save(&self, record: &Record) -> Result<(), Web3Error> {
        self.inner
            .storage
            .set(RECORD_KEY.into(), record.to_bytes())
            .await
    }

    async fn refuse_existing(&self) -> Result<(), Web3Error> {
        if self.load().await?.is_some() {
            return Err(Web3Error::InvalidRequest(
                "a wallet already exists on this device; delete it first".into(),
            ));
        }
        Ok(())
    }

    /// Encrypts and stores `entropy` under a new hardware key.
    async fn store_new(&self, entropy: &[u8]) -> Result<Addresses, Web3Error> {
        let index = self.account_index();
        let addresses = {
            let seed = mnemonic::seed(entropy, "")?;
            derive_addresses(seed.as_ref(), index)?
        };
        self.inner.keys.create_key().await?;
        let data_key = envelope::new_data_key()?;
        let prompt = lock(&self.inner.prompt).clone();
        let wrapped = self.inner.keys.wrap(data_key.clone(), prompt).await?;
        let record = envelope::record(
            &data_key,
            &wrapped,
            entropy,
            BTreeMap::from([(index, addresses.clone())]),
        )?;
        drop(data_key);
        self.save(&record).await?;
        Ok(addresses)
    }

    /// Asks the user to unlock and decrypts the entropy.
    async fn unlock(&self, prompt: UnlockPrompt) -> Result<Zeroizing<Vec<u8>>, Web3Error> {
        let record = self.load().await?.ok_or(Web3Error::NotConnected)?;
        let data_key = self
            .inner
            .keys
            .unwrap(record.wrapped_key()?, prompt)
            .await?;
        envelope::open(&record, &data_key)
    }

    /// The addresses at `index`, deriving and saving them (one unlock) if
    /// the record doesn't have them yet. Creates a wallet if none exists.
    async fn load_or_create(&self, index: u32) -> Result<Addresses, Web3Error> {
        let _busy = self.inner.busy.lock().await;
        let Some(mut record) = self.load().await? else {
            let entropy = mnemonic::generate_entropy()?;
            return self.store_new(&entropy).await;
        };
        if let Some(addresses) = record.addresses.get(&index) {
            return Ok(addresses.clone());
        }
        let prompt = lock(&self.inner.prompt).clone();
        let entropy = self.unlock(prompt).await?;
        let seed = mnemonic::seed(&entropy, "")?;
        let addresses = derive_addresses(seed.as_ref(), index)?;
        record.addresses.insert(index, addresses.clone());
        self.save(&record).await?;
        Ok(addresses)
    }

    fn rpc(&self, chain: &ChainId) -> Result<JsonRpc, Web3Error> {
        lock(&self.inner.rpc).get(chain).cloned().ok_or_else(|| {
            Web3Error::InvalidRequest(format!(
                "set an RPC URL for {chain} with EmbeddedWallet::set_rpc_url to send transactions"
            ))
        })
    }

    async fn sign(
        &self,
        session: Session,
        request: SignRequest,
    ) -> Result<SignResponse, Web3Error> {
        let live = lock(&self.inner.session).clone();
        if live.as_ref().map(|s| &s.id) != Some(&session.id) || session.connector != ID {
            return Err(Web3Error::NotConnected);
        }
        let account = match &request {
            SignRequest::Raw { method, .. } => {
                return Err(Web3Error::UnsupportedMethod(method.clone()));
            }
            other => other.account().cloned().ok_or(Web3Error::NotConnected)?,
        };
        let index = self.account_index();
        let addresses = self
            .load()
            .await?
            .and_then(|r| r.addresses.get(&index).cloned())
            .ok_or(Web3Error::NotConnected)?;
        let ours = addresses
            .for_chain(account.chain())
            .ok_or_else(|| Web3Error::UnsupportedChain(account.chain().clone()))?;
        let same = if account.namespace() == Namespace::EIP155 {
            ours.eq_ignore_ascii_case(account.address())
        } else {
            ours == account.address()
        };
        if !same {
            return Err(Web3Error::InvalidRequest(format!(
                "{account} is not this wallet's account"
            )));
        }
        // Checked before the prompt, so the user isn't asked for nothing.
        let chain = account.chain().clone();
        let passphrase = match chain.namespace() {
            Namespace::STELLAR => Some(stellar::passphrase(&chain)?),
            _ => None,
        };
        if let SignRequest::Transaction { send: true, .. } = &request {
            match chain.namespace() {
                Namespace::STELLAR => {
                    return Err(Web3Error::UnsupportedMethod(
                        "stellar submit: sign with send: false and submit to Horizon".into(),
                    ));
                }
                _ => {
                    self.rpc(&chain)?;
                }
            }
        }

        let signed = {
            let _busy = self.inner.busy.lock().await;
            let prompt = lock(&self.inner.prompt).clone();
            let entropy = self.unlock(prompt).await?;
            let seed = mnemonic::seed(&entropy, "")?;
            drop(entropy);
            sign_with_seed(seed.as_ref(), index, &chain, passphrase, request)?
        };
        match signed {
            Signed::Done(response) => Ok(response),
            Signed::SendEvm(raw) => {
                let hash: String = self
                    .rpc(&chain)?
                    .call("eth_sendRawTransaction", [format!("0x{}", hex(&raw))])
                    .await?;
                Ok(SignResponse::TransactionHash(hash))
            }
            Signed::SendSolana(raw) => {
                let id = solana::transaction_id(&raw)?;
                // The node answers with the first signature, which is the
                // transaction's id; it is known before sending.
                let _: String = self
                    .rpc(&chain)?
                    .call(
                        "sendTransaction",
                        json!([base64(&raw), {"encoding": "base64"}]),
                    )
                    .await?;
                Ok(SignResponse::TransactionHash(
                    nilk_web3::address::solana::encode_base58(&id),
                ))
            }
        }
    }
}

fn sign_with_seed(
    seed: &[u8],
    index: u32,
    chain: &ChainId,
    passphrase: Option<&str>,
    request: SignRequest,
) -> Result<Signed, Web3Error> {
    let unsupported = |what: &str| {
        Err(Web3Error::UnsupportedMethod(format!(
            "{what} on {}",
            chain.namespace()
        )))
    };
    match (chain.namespace(), request) {
        (Namespace::EIP155, SignRequest::Message { message, .. }) => {
            let key = derive::evm_key(seed, index)?;
            Ok(Signed::Done(SignResponse::Signature(evm::personal_sign(
                &key, &message,
            )?)))
        }
        (Namespace::EIP155, SignRequest::TypedData { data, .. }) => {
            let key = derive::evm_key(seed, index)?;
            Ok(Signed::Done(SignResponse::Signature(evm::sign_typed_data(
                &key, &data,
            )?)))
        }
        (
            Namespace::EIP155,
            SignRequest::Transaction {
                transaction: TransactionPayload::Json(json),
                send,
                ..
            },
        ) => {
            let chain_id = chain
                .evm_chain_id()
                .ok_or_else(|| Web3Error::UnsupportedChain(chain.clone()))?;
            let tx = evm::Eip1559::from_json(&json, chain_id)?;
            let key = derive::evm_key(seed, index)?;
            if let Some(from) = json.get("from").and_then(|f| f.as_str())
                && !from.eq_ignore_ascii_case(&evm::address(&key))
            {
                return Err(Web3Error::InvalidRequest(
                    "the transaction's from is not this wallet".into(),
                ));
            }
            let raw = tx.sign(&key)?;
            Ok(if send {
                Signed::SendEvm(raw)
            } else {
                Signed::Done(SignResponse::SignedTransaction(raw))
            })
        }
        (Namespace::SOLANA, SignRequest::Message { message, .. }) => {
            let key = derive::solana_key(seed, index)?;
            Ok(Signed::Done(SignResponse::Signature(solana::sign_message(
                &key, &message,
            ))))
        }
        (
            Namespace::SOLANA,
            SignRequest::Transaction {
                transaction: TransactionPayload::Bytes(bytes),
                send,
                ..
            },
        ) => {
            let key = derive::solana_key(seed, index)?;
            let raw = solana::sign_transaction(&key, &bytes)?;
            Ok(if send {
                Signed::SendSolana(raw)
            } else {
                Signed::Done(SignResponse::SignedTransaction(raw))
            })
        }
        (Namespace::STELLAR, SignRequest::Message { message, .. }) => {
            let key = derive::stellar_key(seed, index)?;
            Ok(Signed::Done(SignResponse::Signature(
                stellar::sign_message(&key, &message),
            )))
        }
        (
            Namespace::STELLAR,
            SignRequest::Transaction {
                transaction: TransactionPayload::Bytes(bytes),
                ..
            },
        ) => {
            let key = derive::stellar_key(seed, index)?;
            let passphrase =
                passphrase.ok_or_else(|| Web3Error::UnsupportedChain(chain.clone()))?;
            Ok(Signed::Done(SignResponse::SignedTransaction(
                stellar::sign_envelope(&key, &bytes, passphrase)?,
            )))
        }
        (_, SignRequest::TypedData { .. }) => unsupported("typed data"),
        (_, SignRequest::Transaction { .. }) => Err(Web3Error::InvalidRequest(format!(
            "the transaction format doesn't match {}",
            chain.namespace()
        ))),
        (_, SignRequest::Message { .. }) => unsupported("message signing"),
        (_, SignRequest::Raw { method, .. }) => Err(Web3Error::UnsupportedMethod(method)),
        (_, _) => unsupported("this request"),
    }
}

/// The wallet's addresses at `index`.
pub(crate) fn derive_addresses(seed: &[u8], index: u32) -> Result<Addresses, Web3Error> {
    Ok(Addresses {
        evm: evm::address(&derive::evm_key(seed, index)?),
        solana: solana::address(&derive::solana_key(seed, index)?),
        stellar: stellar::address(&derive::stellar_key(seed, index)?),
    })
}

fn supported(chain: &ChainId) -> bool {
    match chain.namespace() {
        Namespace::EIP155 => chain.evm_chain_id().is_some(),
        Namespace::SOLANA => true,
        Namespace::STELLAR => stellar::passphrase(chain).is_ok(),
        _ => false,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Connector for EmbeddedWallet {
    fn id(&self) -> &str {
        ID
    }

    fn name(&self) -> &str {
        "Embedded wallet"
    }

    fn namespaces(&self) -> Vec<Namespace> {
        [Namespace::EIP155, Namespace::SOLANA, Namespace::STELLAR]
            .into_iter()
            .filter_map(|n| Namespace::new(n).ok())
            .collect()
    }

    fn connect(&self, request: ConnectRequest) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            if let Some(chain) = request.chains.iter().find(|c| !supported(c)) {
                return Err(Web3Error::UnsupportedChain(chain.clone()));
            }
            let index = self.account_index();
            let addresses = self.load_or_create(index).await?;
            let mut chains: Vec<ChainId> = Vec::new();
            for chain in request.chains.iter().chain(&request.optional_chains) {
                if supported(chain) && !chains.contains(chain) {
                    chains.push(chain.clone());
                }
            }
            let accounts = chains
                .iter()
                .map(|chain| {
                    let address = addresses.for_chain(chain).expect("a supported chain");
                    AccountId::new(chain.clone(), address)
                        .map_err(|e| Web3Error::Other(format!("bad derived address: {e}")))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let session = Session {
                id: format!("{ID}:{index}"),
                connector: ID.into(),
                accounts,
                chains,
                expiry: None,
                peer: Some(Peer {
                    name: "Embedded wallet".into(),
                    url: None,
                    icon: None,
                }),
            };
            *lock(&self.inner.session) = Some(session.clone());
            Ok(session)
        })
    }

    fn disconnect(&self, session: Session) -> BoxFuture<'_, Result<(), Web3Error>> {
        Box::pin(async move {
            let mut live = lock(&self.inner.session);
            if live.as_ref().is_some_and(|s| s.id == session.id) {
                *live = None;
            }
            Ok(())
        })
    }

    fn request(
        &self,
        session: Session,
        request: SignRequest,
    ) -> BoxFuture<'_, Result<SignResponse, Web3Error>> {
        Box::pin(self.sign(session, request))
    }

    fn switch_chain(
        &self,
        session: Session,
        chain: ChainId,
    ) -> BoxFuture<'_, Result<Session, Web3Error>> {
        Box::pin(async move {
            if !supported(&chain) {
                return Err(Web3Error::UnsupportedChain(chain));
            }
            let mut session = session;
            if !session.accounts.iter().any(|a| a.chain() == &chain) {
                let addresses = self.addresses().await?.ok_or(Web3Error::NotConnected)?;
                let address = addresses.for_chain(&chain).expect("a supported chain");
                let account = AccountId::new(chain.clone(), address)
                    .map_err(|e| Web3Error::Other(format!("bad derived address: {e}")))?;
                session.accounts.push(account);
            }
            session.chains.retain(|c| c != &chain);
            session.chains.insert(0, chain);
            *lock(&self.inner.session) = Some(session.clone());
            Ok(session)
        })
    }

    fn events(&self) -> WalletEvents {
        self.inner.hub.subscribe()
    }
}
