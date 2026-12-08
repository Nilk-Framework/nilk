//! Key-value storage that survives restarts: SharedPreferences on Android,
//! UserDefaults on iOS. Values are any serde type, stored as CBOR.
//!
//! ```ignore
//! nilk_storage::set("theme", &"dark").await?;
//! let theme: Option<String> = nilk_storage::get("theme").await?;
//! ```
//!
//! Every function returns a future that owns its arguments: run it in a
//! task (`spawn_then`, `use_resource`). Keep values small (settings, a
//! token): this is not a database.

use std::future::Future;

use nilk::plugin::{Bytes, Call, Channel, PluginError, decode, encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

const CHANNEL: Channel = Channel::new("nilk.storage");

#[derive(Serialize)]
struct Set<'a> {
    key: &'a str,
    value: Bytes,
}

/// The value stored under `key`, or `None`. Fails with code `decode` if
/// it isn't a `T`.
pub fn get<T>(key: &str) -> impl Future<Output = Result<Option<T>, PluginError>> + Send + 'static
where
    T: DeserializeOwned + Send + 'static,
{
    let call = CHANNEL.call::<_, Option<Bytes>>("get", key);
    async move {
        match call.await? {
            Some(bytes) => decode(&bytes.0).map(Some),
            None => Ok(None),
        }
    }
}

/// Stores `value` under `key`, replacing what was there.
pub fn set<T>(key: &str, value: &T) -> Call<()>
where
    T: Serialize + ?Sized,
{
    let value = match encode(value) {
        Ok(bytes) => Bytes(bytes),
        // Fails the call with the same error, when awaited.
        Err(_) => return CHANNEL.call("set", &EncodeFailed),
    };
    CHANNEL.call("set", &Set { key, value })
}

/// Encoding it always fails: [`set`] passes it when the value doesn't
/// encode, so the call fails with code `encode`.
struct EncodeFailed;

impl Serialize for EncodeFailed {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("the value does not encode"))
    }
}

/// Removes the value under `key`, if any.
pub fn remove(key: &str) -> Call<()> {
    CHANNEL.call("remove", key)
}

/// The keys that have a value, in no particular order.
pub fn keys() -> Call<Vec<String>> {
    CHANNEL.call("keys", &())
}

/// Removes every value.
pub fn clear() -> Call<()> {
    CHANNEL.call("clear", &())
}
