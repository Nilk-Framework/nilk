//! Where the auth token is kept between launches, so a later connect can
//! reauthorize without a prompt.
//!
//! The token lets the app ask for signatures, so the default store is
//! `nilk-secure-storage` (Keystore-backed on Android). Disconnecting
//! removes it.

use std::sync::{Arc, Mutex};

use nilk_web3::wallet::BoxFuture;
use serde::{Deserialize, Serialize};

use crate::backend::AuthToken;

/// The key in secure storage.
pub const STORAGE_KEY: &str = "nilk.solana_mwa.auth";

/// A kept authorization: the token and the cluster it is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAuth {
    pub auth_token: AuthToken,
    /// The CAIP-2 id of the cluster.
    pub chain: String,
}

/// Keeps the [`StoredAuth`].
pub trait TokenStore: Send + Sync + 'static {
    fn load(&self) -> BoxFuture<'static, Result<Option<StoredAuth>, String>>;
    fn save(&self, auth: StoredAuth) -> BoxFuture<'static, Result<(), String>>;
    /// Removes the kept authorization.
    fn clear(&self) -> BoxFuture<'static, Result<(), String>>;
}

/// The authorization in `nilk-secure-storage`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SecureTokenStore;

impl TokenStore for SecureTokenStore {
    fn load(&self) -> BoxFuture<'static, Result<Option<StoredAuth>, String>> {
        let call = nilk_secure_storage::get::<StoredAuth>(STORAGE_KEY);
        Box::pin(async move { call.await.map_err(|e| e.to_string()) })
    }

    fn save(&self, auth: StoredAuth) -> BoxFuture<'static, Result<(), String>> {
        let call = nilk_secure_storage::set(STORAGE_KEY, &auth);
        Box::pin(async move { call.await.map_err(|e| e.to_string()) })
    }

    fn clear(&self) -> BoxFuture<'static, Result<(), String>> {
        let call = nilk_secure_storage::remove(STORAGE_KEY);
        Box::pin(async move { call.await.map_err(|e| e.to_string()) })
    }
}

/// The authorization in memory, for tests. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct MemoryTokenStore(Arc<Mutex<Option<StoredAuth>>>);

impl MemoryTokenStore {
    /// An empty store.
    pub fn new() -> MemoryTokenStore {
        MemoryTokenStore::default()
    }

    /// What's stored now.
    pub fn contents(&self) -> Option<StoredAuth> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl TokenStore for MemoryTokenStore {
    fn load(&self) -> BoxFuture<'static, Result<Option<StoredAuth>, String>> {
        let value = self.contents();
        Box::pin(async move { Ok(value) })
    }

    fn save(&self, auth: StoredAuth) -> BoxFuture<'static, Result<(), String>> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(auth);
        Box::pin(async { Ok(()) })
    }

    fn clear(&self) -> BoxFuture<'static, Result<(), String>> {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Box::pin(async { Ok(()) })
    }
}
