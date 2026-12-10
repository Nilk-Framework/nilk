//! [`KeyStore`]: the hardware key that wraps the wallet's data key.
//!
//! On devices it is [`ChannelKeyStore`]: an AES-GCM key in the Android
//! Keystore (StrongBox when there is one), or a P-256 key in the iOS
//! Secure Enclave used with ECIES. Both are bound to the user: every
//! unwrap shows the system's biometric (or passcode) prompt.

use nilk::plugin::{Bytes, Channel};
use nilk_web3::Web3Error;
use nilk_web3::wallet::BoxFuture;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub(crate) const CHANNEL: Channel = Channel::new("nilk.embedded_wallet");

/// The hardware key was invalidated: biometrics were added or removed, or
/// the screen lock was turned off. The wallet can only be restored from
/// its recovery phrase.
pub const KEY_INVALIDATED: &str = "key_invalidated";
/// The device has no screen lock (and no biometrics), so a key bound to
/// the user can't be made.
pub const NO_AUTHENTICATION: &str = "no_authentication";
/// The device can't hold the key: Android below 9 (API 28), or no
/// Secure Enclave (the iOS simulator).
pub const UNSUPPORTED: &str = "unsupported";
/// Too many failed biometric attempts: the system locked biometrics
/// until the device is unlocked with its passcode.
pub const LOCKED_OUT: &str = "locked_out";
/// The hardware key is missing, though a wallet record exists: the app
/// was restored onto another device, or the key was deleted.
pub const KEY_MISSING: &str = "key_missing";

/// The text of the system's unlock prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockPrompt {
    /// The prompt's title, such as "Unlock your wallet".
    pub title: String,
    /// A line under the title (Android), or the reason (iOS).
    #[serde(default)]
    pub subtitle: Option<String>,
    /// The cancel button's label.
    pub cancel: String,
}

impl Default for UnlockPrompt {
    fn default() -> UnlockPrompt {
        UnlockPrompt {
            title: "Unlock your wallet".into(),
            subtitle: Some("Confirm it's you to sign".into()),
            cancel: "Cancel".into(),
        }
    }
}

impl UnlockPrompt {
    /// A prompt with `title` and the default subtitle and cancel label.
    pub fn new(title: impl Into<String>) -> UnlockPrompt {
        UnlockPrompt {
            title: title.into(),
            ..UnlockPrompt::default()
        }
    }

    /// Replaces the subtitle.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> UnlockPrompt {
        self.subtitle = Some(subtitle.into());
        self
    }
}

/// Wraps and unwraps the wallet's 32-byte data key with a key the app
/// can't read. Unwrapping needs the user (a biometric or passcode
/// prompt); wrapping may need it too (Android).
///
/// Implement it to keep the key elsewhere; [`ChannelKeyStore`] is the one
/// for devices and `MemoryKeyStore` (feature `fake`) the one for tests.
pub trait KeyStore: Send + Sync + 'static {
    /// Makes a new hardware key, replacing any old one.
    fn create_key(&self) -> BoxFuture<'_, Result<(), Web3Error>>;

    /// Encrypts `data_key` with the hardware key.
    fn wrap(
        &self,
        data_key: Zeroizing<[u8; 32]>,
        prompt: UnlockPrompt,
    ) -> BoxFuture<'_, Result<Vec<u8>, Web3Error>>;

    /// Decrypts a key [`wrap`](Self::wrap) made, after the user confirms
    /// with `prompt`. Fails with [`Web3Error::UserRejected`] if they
    /// cancel, and with code [`KEY_INVALIDATED`] if the key is gone for
    /// good.
    fn unwrap(
        &self,
        wrapped: Vec<u8>,
        prompt: UnlockPrompt,
    ) -> BoxFuture<'_, Result<Zeroizing<[u8; 32]>, Web3Error>>;

    /// Deletes the hardware key. Deleting a missing key is not an error.
    fn delete_key(&self) -> BoxFuture<'_, Result<(), Web3Error>>;
}

/// The [`KeyStore`] on devices, through the plugin's native code.
///
/// The data key crosses the plugin channel in plaintext when wrapping and
/// unwrapping: the channel is a call within the app's own process, never
/// IPC, and the native side zeroes its copy after use. The CBOR buffers
/// the channel itself makes are not zeroed.
#[derive(Debug, Clone)]
pub struct ChannelKeyStore {
    alias: String,
}

impl Default for ChannelKeyStore {
    fn default() -> ChannelKeyStore {
        ChannelKeyStore::new("nilk.embedded_wallet")
    }
}

#[derive(Serialize)]
struct AliasArgs<'a> {
    alias: &'a str,
}

#[derive(Serialize)]
struct WrapArgs<'a> {
    alias: &'a str,
    data: Bytes,
    prompt: &'a UnlockPrompt,
}

/// What the device can do, from [`ChannelKeyStore::status`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceStatus {
    /// A hardware-backed key can be made here.
    pub supported: bool,
    /// The key would be in a separate secure element (Android StrongBox,
    /// or the Secure Enclave).
    pub secure_element: bool,
    /// Biometrics are enrolled; without them the passcode unlocks.
    pub biometrics: bool,
    /// The device has a screen lock.
    pub device_secure: bool,
    /// A hardware key already exists under this alias.
    pub has_key: bool,
}

impl ChannelKeyStore {
    /// The key under `alias` in the Keystore or Keychain.
    pub fn new(alias: impl Into<String>) -> ChannelKeyStore {
        ChannelKeyStore {
            alias: alias.into(),
        }
    }

    /// What the device supports, to decide whether to offer the wallet.
    pub fn status(&self) -> BoxFuture<'static, Result<DeviceStatus, Web3Error>> {
        let call = CHANNEL.call::<_, DeviceStatus>("status", &AliasArgs { alias: &self.alias });
        Box::pin(async move { Ok(call.await?) })
    }
}

impl KeyStore for ChannelKeyStore {
    fn create_key(&self) -> BoxFuture<'_, Result<(), Web3Error>> {
        let call = CHANNEL.call::<_, ()>("create_key", &AliasArgs { alias: &self.alias });
        Box::pin(async move { Ok(call.await?) })
    }

    fn wrap(
        &self,
        data_key: Zeroizing<[u8; 32]>,
        prompt: UnlockPrompt,
    ) -> BoxFuture<'_, Result<Vec<u8>, Web3Error>> {
        let mut args = WrapArgs {
            alias: &self.alias,
            data: Bytes(data_key.to_vec()),
            prompt: &prompt,
        };
        let call = CHANNEL.call::<_, Bytes>("wrap", &args);
        args.data.0.zeroize();
        Box::pin(async move { Ok(call.await?.0) })
    }

    fn unwrap(
        &self,
        wrapped: Vec<u8>,
        prompt: UnlockPrompt,
    ) -> BoxFuture<'_, Result<Zeroizing<[u8; 32]>, Web3Error>> {
        let args = WrapArgs {
            alias: &self.alias,
            data: Bytes(wrapped),
            prompt: &prompt,
        };
        let call = CHANNEL.call::<_, Bytes>("unwrap", &args);
        Box::pin(async move {
            let mut plain = call.await?;
            let key = to_key(&plain.0);
            plain.0.zeroize();
            key
        })
    }

    fn delete_key(&self) -> BoxFuture<'_, Result<(), Web3Error>> {
        let call = CHANNEL.call::<_, ()>("delete_key", &AliasArgs { alias: &self.alias });
        Box::pin(async move { Ok(call.await?) })
    }
}

fn to_key(bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, Web3Error> {
    if bytes.len() != 32 {
        return Err(Web3Error::Other(
            "the unwrapped key has the wrong length".into(),
        ));
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(bytes);
    Ok(key)
}

#[cfg(any(test, feature = "fake"))]
pub use fake::MemoryKeyStore;

#[cfg(any(test, feature = "fake"))]
mod fake {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use chacha20poly1305::aead::{Aead, KeyInit};
    use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
    use nilk::plugin::PluginError;

    use super::*;

    /// A [`KeyStore`] in memory, for host tests (feature `fake`). Its
    /// "hardware key" is a random key in this struct, and every unwrap
    /// counts as one unlock. Never use it in an app: nothing protects
    /// the key.
    #[derive(Clone, Default)]
    pub struct MemoryKeyStore {
        inner: Arc<Inner>,
    }

    #[derive(Default)]
    struct Inner {
        key: Mutex<Option<Zeroizing<[u8; 32]>>>,
        reject: AtomicBool,
        unlocks: AtomicUsize,
        prompts: Mutex<Vec<UnlockPrompt>>,
    }

    impl std::fmt::Debug for MemoryKeyStore {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("MemoryKeyStore")
                .field("unlocks", &self.unlocks())
                .finish_non_exhaustive()
        }
    }

    impl MemoryKeyStore {
        /// An empty store, with no key yet.
        pub fn new() -> MemoryKeyStore {
            MemoryKeyStore::default()
        }

        /// Makes the next prompts fail as if the user cancelled.
        pub fn set_reject(&self, reject: bool) {
            self.inner.reject.store(reject, Ordering::SeqCst);
        }

        /// Drops the key, as a biometric change does on a device.
        pub fn invalidate(&self) {
            *self.inner.key.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }

        /// How many unwraps succeeded.
        pub fn unlocks(&self) -> usize {
            self.inner.unlocks.load(Ordering::SeqCst)
        }

        /// The prompts shown so far.
        pub fn prompts(&self) -> Vec<UnlockPrompt> {
            self.inner
                .prompts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }

        /// Whether a key exists.
        pub fn has_key(&self) -> bool {
            self.key().is_some()
        }

        fn key(&self) -> Option<Zeroizing<[u8; 32]>> {
            self.inner
                .key
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }

        fn prompt(&self, prompt: UnlockPrompt) -> Result<Zeroizing<[u8; 32]>, Web3Error> {
            self.inner
                .prompts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(prompt);
            if self.inner.reject.load(Ordering::SeqCst) {
                return Err(Web3Error::UserRejected);
            }
            self.key().ok_or_else(|| {
                Web3Error::from(PluginError::new(KEY_INVALIDATED, "the key is gone"))
            })
        }
    }

    impl KeyStore for MemoryKeyStore {
        fn create_key(&self) -> BoxFuture<'_, Result<(), Web3Error>> {
            Box::pin(async move {
                let key = crate::envelope::new_data_key()?;
                *self.inner.key.lock().unwrap_or_else(|e| e.into_inner()) = Some(key);
                Ok(())
            })
        }

        fn wrap(
            &self,
            data_key: Zeroizing<[u8; 32]>,
            prompt: UnlockPrompt,
        ) -> BoxFuture<'_, Result<Vec<u8>, Web3Error>> {
            Box::pin(async move {
                let key = self.prompt(prompt)?;
                let mut nonce = [0u8; 24];
                getrandom::fill(&mut nonce).map_err(|e| Web3Error::Other(e.to_string()))?;
                let sealed = XChaCha20Poly1305::new(<&Key>::from(&*key))
                    .encrypt(&XNonce::from(nonce), data_key.as_slice())
                    .map_err(|_| Web3Error::Other("wrap failed".into()))?;
                Ok([nonce.as_slice(), &sealed].concat())
            })
        }

        fn unwrap(
            &self,
            wrapped: Vec<u8>,
            prompt: UnlockPrompt,
        ) -> BoxFuture<'_, Result<Zeroizing<[u8; 32]>, Web3Error>> {
            Box::pin(async move {
                let key = self.prompt(prompt)?;
                if wrapped.len() < 24 {
                    return Err(Web3Error::Other("bad wrapped key".into()));
                }
                let nonce: [u8; 24] = wrapped[..24].try_into().expect("24 bytes");
                let plain = XChaCha20Poly1305::new(<&Key>::from(&*key))
                    .decrypt(&XNonce::from(nonce), &wrapped[24..])
                    .map(Zeroizing::new)
                    .map_err(|_| {
                        Web3Error::from(PluginError::new(KEY_INVALIDATED, "wrapped by another key"))
                    })?;
                self.inner.unlocks.fetch_add(1, Ordering::SeqCst);
                to_key(&plain)
            })
        }

        fn delete_key(&self) -> BoxFuture<'_, Result<(), Web3Error>> {
            Box::pin(async move {
                self.invalidate();
                Ok(())
            })
        }
    }
}
