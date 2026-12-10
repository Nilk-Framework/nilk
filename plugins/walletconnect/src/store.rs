//! Where the client keeps its state between launches: the relay identity,
//! pairings and sessions, with their symmetric keys (#48).
//!
//! The state holds secrets, so the default store is `nilk-secure-storage`
//! (Keystore-backed on Android, the Keychain on iOS). It's one JSON
//! value under one key; disconnecting the last session removes it.

use std::sync::{Arc, Mutex};

use nilk_web3::wallet::BoxFuture;
use serde::{Deserialize, Serialize};

use crate::protocol::{PeerMetadata, SessionNamespace};

/// The key in secure storage.
pub const STORAGE_KEY: &str = "nilk.walletconnect.state";

/// Keeps the client's state.
pub trait StateStore: Send + Sync + 'static {
    fn load(&self) -> BoxFuture<'static, Result<Option<String>, String>>;
    fn save(&self, state: String) -> BoxFuture<'static, Result<(), String>>;
    /// Removes every trace of the state.
    fn clear(&self) -> BoxFuture<'static, Result<(), String>>;
}

/// The state in `nilk-secure-storage`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SecureStore;

impl StateStore for SecureStore {
    fn load(&self) -> BoxFuture<'static, Result<Option<String>, String>> {
        Box::pin(async {
            nilk_secure_storage::get::<String>(STORAGE_KEY)
                .await
                .map_err(|e| e.to_string())
        })
    }

    fn save(&self, state: String) -> BoxFuture<'static, Result<(), String>> {
        let call = nilk_secure_storage::set(STORAGE_KEY, &state);
        Box::pin(async move { call.await.map_err(|e| e.to_string()) })
    }

    fn clear(&self) -> BoxFuture<'static, Result<(), String>> {
        let call = nilk_secure_storage::remove(STORAGE_KEY);
        Box::pin(async move { call.await.map_err(|e| e.to_string()) })
    }
}

/// The state in memory, for tests. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore(Arc<Mutex<Option<String>>>);

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore::default()
    }

    /// What's stored now.
    pub fn contents(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl StateStore for MemoryStore {
    fn load(&self) -> BoxFuture<'static, Result<Option<String>, String>> {
        let value = self.contents();
        Box::pin(async move { Ok(value) })
    }

    fn save(&self, state: String) -> BoxFuture<'static, Result<(), String>> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(state);
        Box::pin(async { Ok(()) })
    }

    fn clear(&self) -> BoxFuture<'static, Result<(), String>> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Box::pin(async { Ok(()) })
    }
}

/// The stored state. Keys are hex.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Persisted {
    /// The relay identity's Ed25519 seed.
    pub client_seed: Option<String>,
    #[serde(default)]
    pub pairings: Vec<StoredPairing>,
    #[serde(default)]
    pub sessions: Vec<StoredSession>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredPairing {
    pub topic: String,
    pub sym_key: String,
    /// Seconds since the epoch.
    pub expiry: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredSession {
    pub topic: String,
    pub sym_key: String,
    pub pairing_topic: String,
    pub namespaces: std::collections::BTreeMap<String, SessionNamespace>,
    pub peer: PeerMetadata,
    /// Seconds since the epoch.
    pub expiry: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_keeps_and_clears() {
        let store = MemoryStore::new();
        let copy = store.clone();
        futures_executor(store.save("x".into())).unwrap();
        assert_eq!(copy.contents().as_deref(), Some("x"));
        futures_executor(store.clear()).unwrap();
        assert_eq!(copy.contents(), None);
    }

    fn futures_executor<T>(f: BoxFuture<'static, T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }
}
