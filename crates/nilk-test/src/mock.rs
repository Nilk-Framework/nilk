//! A mock of the native side of plugins.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use nilk_core::plugin::{self, Hub, Native, PluginError, Request};
use serde::Serialize;
use serde::de::DeserializeOwned;

type Handler = Box<dyn Fn(&[u8]) -> Result<Vec<u8>, PluginError> + Send + Sync>;

#[derive(Default)]
struct State {
    handlers: Mutex<HashMap<(String, String), Handler>>,
    calls: Mutex<Vec<(String, String, Vec<u8>)>>,
    listening: Mutex<BTreeSet<(String, String)>>,
}

struct MockNative(Arc<State>);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Native for MockNative {
    fn call(&self, hub: &Arc<Hub>, request: Request) {
        let Request {
            channel,
            method,
            id,
            args,
        } = request;
        if method == "_listen" || method == "_cancel" {
            let event: String = plugin::decode(&args).unwrap_or_default();
            let mut listening = lock(&self.0.listening);
            if method == "_listen" {
                listening.insert((channel, event));
            } else {
                listening.remove(&(channel, event));
            }
            return;
        }
        lock(&self.0.calls).push((channel.clone(), method.clone(), args.clone()));
        let result = match lock(&self.0.handlers).get(&(channel.clone(), method.clone())) {
            Some(handler) => handler(&args),
            None => Err(PluginError::new(
                PluginError::UNIMPLEMENTED,
                format!("the mock has no {channel}.{method}"),
            )),
        };
        hub.reply(id, result);
    }
}

/// Stands in for the native side of plugins in tests: answers calls with
/// the handlers given to [`on`](Self::on), records them, and sends events.
/// Calls made on this thread, and by the tasks it spawns, reach it, until
/// it is dropped. Methods without a handler fail with `unimplemented`.
///
/// ```ignore
/// let native = MockPlatform::install();
/// native.on("nilk.battery", "level", |()| Ok(0.5));
/// ```
pub struct MockPlatform {
    hub: Arc<Hub>,
    state: Arc<State>,
}

impl MockPlatform {
    pub fn install() -> MockPlatform {
        let state = Arc::new(State::default());
        let hub = Hub::new(MockNative(state.clone()));
        plugin::set_thread_hub(Some(hub.clone()));
        MockPlatform { hub, state }
    }

    /// Answers `channel`.`method` with `f`, called on the thread that makes
    /// the call, with the decoded arguments.
    pub fn on<A, R>(
        &self,
        channel: &str,
        method: &str,
        f: impl Fn(A) -> Result<R, PluginError> + Send + Sync + 'static,
    ) -> &Self
    where
        A: DeserializeOwned,
        R: Serialize,
    {
        let handler: Handler = Box::new(move |args| plugin::encode(&f(plugin::decode(args)?)?));
        lock(&self.state.handlers).insert((channel.to_owned(), method.to_owned()), handler);
        self
    }

    /// Sends event `event` of `channel` with `value`, as native code would.
    /// Listeners get it on the next flush (`TestApp::settle`).
    pub fn emit<T: Serialize>(&self, channel: &str, event: &str, value: &T) {
        let bytes = plugin::encode(value).expect("event value encodes");
        self.hub.emit(channel, event, bytes);
    }

    /// The methods called so far, as `channel.method`, in order.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.state.calls)
            .iter()
            .map(|(c, m, _)| format!("{c}.{m}"))
            .collect()
    }

    /// The arguments of each call to `channel`.`method`, in order.
    pub fn args<A: DeserializeOwned>(&self, channel: &str, method: &str) -> Vec<A> {
        lock(&self.state.calls)
            .iter()
            .filter(|(c, m, _)| c == channel && m == method)
            .map(|(_, _, a)| plugin::decode(a).expect("arguments decode"))
            .collect()
    }

    /// Whether Rust listens to event `event` of `channel`.
    pub fn listening(&self, channel: &str, event: &str) -> bool {
        lock(&self.state.listening).contains(&(channel.to_owned(), event.to_owned()))
    }
}

impl Drop for MockPlatform {
    fn drop(&mut self) {
        plugin::set_thread_hub(None);
    }
}
