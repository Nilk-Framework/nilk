//! [`Storage`]: where the wallet's encrypted record is kept.

use nilk::plugin::Bytes;
use nilk_web3::Web3Error;
use nilk_web3::wallet::BoxFuture;

/// Keeps byte strings under names. The wallet only stores what is safe
/// at rest (the encrypted entropy, the wrapped data key and public
/// addresses), but still keeps it in secure storage, so it can't be
/// copied off the device with a backup.
pub trait Storage: Send + Sync + 'static {
    /// The bytes under `key`, or `None`.
    fn get(&self, key: String) -> BoxFuture<'_, Result<Option<Vec<u8>>, Web3Error>>;
    /// Stores `value` under `key`, replacing what was there.
    fn set(&self, key: String, value: Vec<u8>) -> BoxFuture<'_, Result<(), Web3Error>>;
    /// Removes `key`. Removing a missing key is not an error.
    fn remove(&self, key: String) -> BoxFuture<'_, Result<(), Web3Error>>;
}

/// [`Storage`] in nilk-secure-storage: the Android Keystore-encrypted
/// store, or the iOS Keychain.
#[derive(Debug, Clone, Copy, Default)]
pub struct SecureStorage;

impl Storage for SecureStorage {
    fn get(&self, key: String) -> BoxFuture<'_, Result<Option<Vec<u8>>, Web3Error>> {
        let call = nilk_secure_storage::get::<Bytes>(&key);
        Box::pin(async move { Ok(call.await?.map(|b| b.0)) })
    }

    fn set(&self, key: String, value: Vec<u8>) -> BoxFuture<'_, Result<(), Web3Error>> {
        let call = nilk_secure_storage::set(&key, &Bytes(value));
        Box::pin(async move { Ok(call.await?) })
    }

    fn remove(&self, key: String) -> BoxFuture<'_, Result<(), Web3Error>> {
        let call = nilk_secure_storage::remove(&key);
        Box::pin(async move { Ok(call.await?) })
    }
}

#[cfg(any(test, feature = "fake"))]
pub use fake::MemoryStorage;

#[cfg(any(test, feature = "fake"))]
mod fake {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// [`Storage`] in a map, for host tests (feature `fake`).
    #[derive(Debug, Clone, Default)]
    pub struct MemoryStorage {
        map: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    }

    impl MemoryStorage {
        /// An empty store.
        pub fn new() -> MemoryStorage {
            MemoryStorage::default()
        }

        /// The names that have a value.
        pub fn keys(&self) -> Vec<String> {
            self.lock().keys().cloned().collect()
        }

        /// The bytes under `key`, read directly.
        pub fn raw(&self, key: &str) -> Option<Vec<u8>> {
            self.lock().get(key).cloned()
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Vec<u8>>> {
            self.map.lock().unwrap_or_else(|e| e.into_inner())
        }
    }

    impl Storage for MemoryStorage {
        fn get(&self, key: String) -> BoxFuture<'_, Result<Option<Vec<u8>>, Web3Error>> {
            let value = self.lock().get(&key).cloned();
            Box::pin(async move { Ok(value) })
        }

        fn set(&self, key: String, value: Vec<u8>) -> BoxFuture<'_, Result<(), Web3Error>> {
            self.lock().insert(key, value);
            Box::pin(async move { Ok(()) })
        }

        fn remove(&self, key: String) -> BoxFuture<'_, Result<(), Web3Error>> {
            self.lock().remove(&key);
            Box::pin(async move { Ok(()) })
        }
    }
}
