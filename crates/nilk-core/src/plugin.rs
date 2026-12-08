//! Plugins: typed calls from Rust to native (Kotlin, Swift) code.
//!
//! A plugin is a crate with a Rust API over a [`Channel`] and the native
//! code that answers it. Rust calls a method with arguments any serde type
//! can hold, and gets back a typed result or a [`PluginError`]; native code
//! can also send events, which Rust receives as a stream. Values cross the
//! boundary as CBOR: on the native side they are plain maps, lists,
//! strings, numbers, booleans, byte arrays and null.
//!
//! ```ignore
//! const CHANNEL: Channel = Channel::new("nilk.battery");
//!
//! pub async fn level() -> Result<f64, PluginError> {
//!     CHANNEL.call("level", &()).await
//! }
//! ```
//!
//! `cargo nilk` finds the plugins an app depends on from their
//! `[package.metadata.nilk.plugin]` and builds their native code into the
//! app: see `cargo nilk plugin new`.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::sync::{mpsc, oneshot};

use crate::task::{self, TaskHandle};

/// An error from a plugin call: a short machine-readable `code` and a
/// message for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginError {
    pub code: String,
    pub message: String,
}

impl PluginError {
    /// Codes Nilk itself uses.
    pub const UNIMPLEMENTED: &str = "unimplemented";
    pub const NO_PLATFORM: &str = "no_platform";
    pub const DECODE: &str = "decode";
    pub const ENCODE: &str = "encode";
    pub const CANCELLED: &str = "cancelled";

    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        PluginError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// Whether the error has code `code`.
    pub fn is(&self, code: &str) -> bool {
        self.code == code
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PluginError {}

/// Encodes `value` as CBOR.
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, PluginError> {
    let mut out = Vec::new();
    ciborium::into_writer(value, &mut out)
        .map_err(|e| PluginError::new(PluginError::ENCODE, e.to_string()))?;
    Ok(out)
}

/// Decodes CBOR `bytes` as a `T`.
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, PluginError> {
    ciborium::from_reader(bytes).map_err(|e| PluginError::new(PluginError::DECODE, e.to_string()))
}

/// Bytes that cross to native code as one CBOR byte string (a `ByteArray`
/// in Kotlin, `Data` in Swift), where a `Vec<u8>` would be a list of
/// numbers.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Bytes(pub Vec<u8>);

impl fmt::Debug for Bytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bytes({} bytes)", self.0.len())
    }
}

impl Serialize for Bytes {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for Bytes {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Bytes;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("bytes")
            }
            fn visit_bytes<E>(self, v: &[u8]) -> Result<Bytes, E> {
                Ok(Bytes(v.to_vec()))
            }
            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Bytes, E> {
                Ok(Bytes(v))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Bytes, A::Error> {
                let mut out = Vec::new();
                while let Some(b) = seq.next_element::<u8>()? {
                    out.push(b);
                }
                Ok(Bytes(out))
            }
        }
        // Not deserialize_bytes: ciborium reads only byte strings that fit
        // its 4 KiB scratch buffer that way.
        d.deserialize_byte_buf(V)
    }
}

// ---------------------------------------------------------------------------
// The native side

/// A call to deliver to native code.
pub struct Request {
    pub channel: String,
    pub method: String,
    /// Identifies the call in [`Hub::reply`]. Zero for `_listen` and
    /// `_cancel`, which expect no reply.
    pub id: u64,
    /// The arguments, as CBOR.
    pub args: Vec<u8>,
}

/// The native side of the plugins, as the platform (or a test mock)
/// implements it. `call` may be called from any thread: deliver the request
/// to the plugin (on the main thread, typically) and answer it later with
/// [`Hub::reply`].
///
/// Besides the plugin's own methods, it receives `_listen` and `_cancel`
/// with the name of an event (as a CBOR string) when Rust starts and stops
/// listening to it.
pub trait Native: Send + Sync + 'static {
    fn call(&self, hub: &Arc<Hub>, request: Request);
}

type Reply = Result<Vec<u8>, PluginError>;
/// Where an event goes: a stream read by a task, or a UI-thread callback.
enum Target {
    Stream(mpsc::UnboundedSender<Vec<u8>>),
    Ui(task::Sink),
}
type Subscribers = HashMap<(String, String), Vec<(u64, Target)>>;

/// Connects Rust to one native side: routes calls to it, and its replies
/// and events back.
pub struct Hub {
    native: Box<dyn Native>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
    subscribers: Mutex<Subscribers>,
}

impl Hub {
    pub fn new(native: impl Native) -> Arc<Hub> {
        Arc::new(Hub {
            native: Box::new(native),
            next_id: AtomicU64::new(1),
            pending: Mutex::new(HashMap::new()),
            subscribers: Mutex::new(HashMap::new()),
        })
    }

    /// Answers call `id`: its result as CBOR, or an error.
    pub fn reply(&self, id: u64, result: Result<Vec<u8>, PluginError>) {
        let sender = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        if let Some(sender) = sender {
            let _ = sender.send(result);
        }
    }

    /// Delivers event `event` of `channel`, with its value as CBOR, to the
    /// Rust code listening to it.
    pub fn emit(&self, channel: &str, event: &str, value: Vec<u8>) {
        let mut subs = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(list) = subs.get_mut(&(channel.to_owned(), event.to_owned())) {
            list.retain(|(_, target)| match target {
                Target::Stream(tx) => tx.send(value.clone()).is_ok(),
                Target::Ui(sink) => {
                    sink.push(value.clone());
                    true
                }
            });
        }
    }

    fn call(self: &Arc<Self>, request: Request) {
        self.native.call(self, request);
    }

    fn subscribe(self: &Arc<Self>, channel: &str, event: &str, target: Target) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let first = {
            let mut subs = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
            let list = subs
                .entry((channel.to_owned(), event.to_owned()))
                .or_default();
            list.push((id, target));
            list.len() == 1
        };
        if first {
            self.control(channel, "_listen", event);
        }
        id
    }

    fn unsubscribe(self: &Arc<Self>, channel: &str, event: &str, id: u64) {
        let last = {
            let mut subs = self.subscribers.lock().unwrap_or_else(|e| e.into_inner());
            let key = (channel.to_owned(), event.to_owned());
            let Some(list) = subs.get_mut(&key) else {
                return;
            };
            list.retain(|(i, _)| *i != id);
            let last = list.is_empty();
            if last {
                subs.remove(&key);
            }
            last
        };
        if last {
            self.control(channel, "_cancel", event);
        }
    }

    fn control(self: &Arc<Self>, channel: &str, what: &str, event: &str) {
        self.call(Request {
            channel: channel.to_owned(),
            method: what.to_owned(),
            id: 0,
            args: encode(event).unwrap_or_default(),
        });
    }
}

static GLOBAL: RwLock<Option<Arc<Hub>>> = RwLock::new(None);

thread_local! {
    // Already `const`; clippy 1.100 still flags it.
    #[allow(clippy::missing_const_for_thread_local)]
    static LOCAL: std::cell::RefCell<Option<Arc<Hub>>> = const { std::cell::RefCell::new(None) };
}

tokio::task_local! {
    static TASK_HUB: Arc<Hub>;
}

/// Sets the platform's hub, used by every thread.
#[doc(hidden)]
pub fn set_global_hub(hub: Option<Arc<Hub>>) {
    *GLOBAL.write().unwrap_or_else(|e| e.into_inner()) = hub;
}

/// The platform's hub: platform code answers calls through it.
#[doc(hidden)]
pub fn global_hub() -> Option<Arc<Hub>> {
    GLOBAL.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sets the hub of this thread (and of the tasks it spawns), in front of
/// the global one. For test mocks.
#[doc(hidden)]
pub fn set_thread_hub(hub: Option<Arc<Hub>>) {
    LOCAL.with_borrow_mut(|h| *h = hub);
}

fn current_hub() -> Option<Arc<Hub>> {
    LOCAL
        .with_borrow(Clone::clone)
        .or_else(|| TASK_HUB.try_with(Clone::clone).ok())
        .or_else(global_hub)
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Runs `future` with this thread's hub (if it has its own), so plugin
/// calls made on the pool reach the same native side.
pub(crate) fn scoped<T: 'static>(future: impl Future<Output = T> + Send + 'static) -> BoxFuture<T> {
    match LOCAL.with_borrow(Clone::clone) {
        Some(hub) => Box::pin(TASK_HUB.scope(hub, future)),
        None => Box::pin(future),
    }
}

// ---------------------------------------------------------------------------
// Channels

/// A plugin's connection to its native code, named like `"nilk.storage"`
/// (the name its native class answers to).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Channel {
    name: &'static str,
}

/// The result of a [`Channel::call`], once it arrives: a future that owns
/// everything it needs (it may outlive the arguments), to run in a task.
#[must_use = "a call does nothing until it is awaited"]
pub struct Call<R>(BoxFuture<Result<R, PluginError>>);

impl<R> Future for Call<R> {
    type Output = Result<R, PluginError>;

    fn poll(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        self.0.as_mut().poll(cx)
    }
}

/// Removes the pending call if its future is dropped first.
struct PendingCall {
    hub: Arc<Hub>,
    id: u64,
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        self.hub
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
    }
}

impl Channel {
    pub const fn new(name: &'static str) -> Channel {
        Channel { name }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Calls `method` with `args`, now, and returns the native result as a
    /// future. Calls reach native code in the order they are made. Use it
    /// in a task (`spawn_then`, `use_resource`, ..). Fails with code
    /// `unimplemented` if the platform has no such plugin or method, and
    /// `no_platform` where there is no native side at all (in tests
    /// without a mock).
    pub fn call<A, R>(&self, method: &str, args: &A) -> Call<R>
    where
        A: Serialize + ?Sized,
        R: DeserializeOwned + Send + 'static,
    {
        Call(Box::pin(self.call_encoded(method, encode(args))))
    }

    fn call_encoded<R>(
        &self,
        method: &str,
        args: Result<Vec<u8>, PluginError>,
    ) -> impl Future<Output = Result<R, PluginError>> + Send + 'static + use<R>
    where
        R: DeserializeOwned + Send + 'static,
    {
        // Sent now, on the caller's thread, so calls reach native code in
        // the order they were made, whenever their tasks run.
        let sent = (|| {
            let hub = current_hub().ok_or_else(|| {
                PluginError::new(
                    PluginError::NO_PLATFORM,
                    format!(
                        "no native side to call {}.{method} (mock it in tests)",
                        self.name
                    ),
                )
            })?;
            let args = args?;
            let id = hub.next_id.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = oneshot::channel();
            hub.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, tx);
            let pending = PendingCall {
                hub: hub.clone(),
                id,
            };
            hub.call(Request {
                channel: self.name.to_owned(),
                method: method.to_owned(),
                id,
                args,
            });
            Ok((pending, rx))
        })();
        async move {
            let (_pending, rx) = sent?;
            let bytes = rx
                .await
                .map_err(|_| PluginError::new(PluginError::CANCELLED, "the call was dropped"))??;
            decode(&bytes)
        }
    }

    /// The values of event `event`, as they arrive. Listening starts now
    /// and stops when the stream is dropped.
    pub fn events<T: DeserializeOwned>(&self, event: &str) -> EventStream<T> {
        let sub = current_hub().map(|hub| {
            let (tx, rx) = mpsc::unbounded_channel();
            let id = hub.subscribe(self.name, event, Target::Stream(tx));
            (
                Subscription {
                    hub,
                    channel: self.name,
                    event: event.to_owned(),
                    id,
                },
                rx,
            )
        });
        EventStream {
            sub,
            _value: std::marker::PhantomData,
        }
    }

    /// Calls `f` on the UI thread with each value of event `event`, until
    /// the returned task is cancelled. Started while a component renders
    /// (in `use_hook`, say) or from its effects, it stops when the
    /// component unmounts. Values that don't decode as `T` are logged and
    /// skipped.
    pub fn listen<T>(&self, event: &str, f: impl FnMut(T) + 'static) -> TaskHandle
    where
        T: DeserializeOwned + Send + 'static,
    {
        let mut f = f;
        let name = format!("{}.{event}", self.name);
        let (handle, sink) = task::sink(move |bytes: Vec<u8>| match decode::<T>(&bytes) {
            Ok(v) => f(v),
            Err(e) => log::warn!("event {name}: {e}"),
        });
        if let Some(hub) = current_hub() {
            let id = hub.subscribe(self.name, event, Target::Ui(sink));
            let sub = Subscription {
                hub,
                channel: self.name,
                event: event.to_owned(),
                id,
            };
            task::set_stop(handle, move || drop(sub));
        }
        handle
    }
}

struct Subscription {
    hub: Arc<Hub>,
    channel: &'static str,
    event: String,
    id: u64,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.channel, &self.event, self.id);
    }
}

/// The values of a plugin event: see [`Channel::events`].
pub struct EventStream<T> {
    sub: Option<(Subscription, mpsc::UnboundedReceiver<Vec<u8>>)>,
    _value: std::marker::PhantomData<fn() -> T>,
}

impl<T: DeserializeOwned> EventStream<T> {
    /// The next value, or `None` once there can be no more (no native
    /// side).
    pub async fn next(&mut self) -> Option<Result<T, PluginError>> {
        let (_, rx) = self.sub.as_mut()?;
        let bytes = rx.recv().await?;
        Some(decode(&bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_a_cbor_byte_string() {
        let encoded = encode(&Bytes(vec![1, 2, 3])).unwrap();
        // Major type 2 (byte string), length 3.
        assert_eq!(encoded, [0x43, 1, 2, 3]);
        assert_eq!(decode::<Bytes>(&encoded).unwrap(), Bytes(vec![1, 2, 3]));
        // A list of numbers decodes too.
        let list = encode(&vec![4u8, 5]).unwrap();
        assert_eq!(decode::<Bytes>(&list).unwrap(), Bytes(vec![4, 5]));
        // A photo's worth, inside a struct.
        #[derive(Serialize, serde::Deserialize, PartialEq, Debug)]
        struct Image {
            bytes: Bytes,
        }
        let big = Image {
            bytes: Bytes((0..3_000_000).map(|i| i as u8).collect()),
        };
        assert_eq!(decode::<Image>(&encode(&big).unwrap()).unwrap(), big);
    }
}
