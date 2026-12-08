//! The app's lifecycle: foreground and background, memory warnings, and
//! state saved across Android activity recreation and process death.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::hooks::use_hook;
use crate::reactive::{self, ScopeId, Signal, untrack};

/// Whether the app is in the foreground.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppState {
    /// In the foreground and receiving input.
    #[default]
    Active,
    /// Visible but not receiving input: a system dialog or the app switcher
    /// is over it, or it is about to go to (or come back from) the
    /// background.
    Inactive,
    /// Not visible. The platform may stop the process from here on without
    /// further notice: save what must not be lost.
    Background,
}

type Saver = Rc<dyn Fn() -> Option<ciborium::Value>>;
/// A memory warning handler: its id and component.
type MemoryHandler = (u64, ScopeId, Rc<dyn Fn()>);

// clippy 1.100 flags `const` initializers here anyway.
thread_local! {
    #[allow(clippy::missing_const_for_thread_local)]
    static APP_STATE: Cell<Option<Signal<AppState>>> = const { Cell::new(None) };
    #[allow(clippy::missing_const_for_thread_local)]
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    #[allow(clippy::missing_const_for_thread_local)]
    static MEMORY: RefCell<Vec<MemoryHandler>> = const { RefCell::new(Vec::new()) };
    /// Saved state not yet claimed by a `use_saved_signal`.
    #[allow(clippy::missing_const_for_thread_local)]
    static RESTORED: RefCell<BTreeMap<String, ciborium::Value>> = const { RefCell::new(BTreeMap::new()) };
    /// The live saved signals, by key.
    static SAVERS: RefCell<HashMap<String, (u64, Saver)>> = RefCell::new(HashMap::new());
}

fn next_id() -> u64 {
    NEXT_ID.with(|n| n.replace(n.get() + 1))
}

pub(crate) fn set_app_state_signal(signal: Option<Signal<AppState>>) {
    APP_STATE.with(|s| s.set(signal));
}

/// Sets the app state (from `VirtualDom::set_app_state`). Returns whether
/// it changed.
pub(crate) fn set_app_state(state: AppState) -> bool {
    let Some(signal) = APP_STATE.with(Cell::get) else {
        return false;
    };
    if signal.peek() == state {
        return false;
    }
    log::debug!("app state: {state:?}");
    signal.set(state);
    true
}

/// Whether the app is active, inactive or in the background. Reading it
/// subscribes the component, which re-renders when it changes. Like
/// [`use_window`](crate::use_window), it may be called anywhere, including
/// in effects: an effect that reads it runs again on every change.
pub fn use_app_state() -> AppState {
    APP_STATE
        .with(Cell::get)
        .map(|s| s.get())
        .unwrap_or_default()
}

/// Calls `f` when the system is low on memory: drop caches and anything
/// else that can be rebuilt. `f` is captured on the first render.
#[track_caller]
pub fn use_memory_warning(f: impl Fn() + 'static) {
    use_hook(|| {
        let Some(scope) = reactive::current_owner() else {
            return;
        };
        let id = next_id();
        MEMORY.with_borrow_mut(|m| m.push((id, scope, Rc::new(f))));
        reactive::on_dispose(scope, move || {
            MEMORY.with_borrow_mut(|m| m.retain(|(i, ..)| *i != id));
        });
    });
}

/// Runs the memory warning handlers (from `VirtualDom::memory_warning`).
pub(crate) fn memory_warning() {
    log::info!("memory warning");
    let handlers: Vec<_> =
        MEMORY.with_borrow(|m| m.iter().map(|(_, s, f)| (*s, f.clone())).collect());
    for (scope, f) in handlers {
        reactive::with_owner(scope, || untrack(|| f()));
    }
}

/// A signal whose value is saved when the platform may stop the app, and
/// restored when it comes back: after Android recreates the activity, or
/// restarts the process the system stopped while the app was in the
/// background. Elsewhere it is an ordinary [`use_signal`](crate::use_signal).
///
/// `key` names the value in the saved state: use a different key for each
/// saved signal mounted at the same time (a later one replaces an earlier
/// one with the same key). A saved value no component has claimed yet (a
/// screen not open yet) is kept until one does. If the saved value no
/// longer decodes as `T` (the type changed), `init` is used.
///
/// Keep saved state small, such as text being typed or a selected tab:
/// Android limits it to a few hundred kilobytes for the whole app. Data
/// belongs in storage.
#[track_caller]
pub fn use_saved_signal<T>(key: &str, init: impl FnOnce() -> T) -> Signal<T>
where
    T: Serialize + DeserializeOwned + 'static,
{
    use_hook(|| {
        let restored = RESTORED.with_borrow_mut(|r| r.remove(key));
        let value = match restored.map(|v| v.deserialized::<T>()) {
            Some(Ok(v)) => v,
            Some(Err(e)) => {
                log::warn!("saved state {key:?} could not be restored ({e}); starting afresh");
                init()
            }
            None => init(),
        };
        let signal = Signal::new(value);
        let id = next_id();
        let k = key.to_owned();
        let saver: Saver = Rc::new(move || {
            signal.with_peek(|v| match ciborium::Value::serialized(v) {
                Ok(v) => Some(v),
                Err(e) => {
                    log::error!("saved state {k:?} could not be encoded: {e}");
                    None
                }
            })
        });
        let replaced = SAVERS.with_borrow_mut(|s| s.insert(key.to_owned(), (id, saver)));
        if replaced.is_some() {
            log::warn!("two saved signals use the key {key:?}: only the newer one is saved");
        }
        if let Some(scope) = reactive::current_owner() {
            let key = key.to_owned();
            reactive::on_dispose(scope, move || {
                SAVERS.with_borrow_mut(|s| {
                    if s.get(&key).is_some_and(|(i, _)| *i == id) {
                        s.remove(&key);
                    }
                })
            });
        }
        signal
    })
}

/// Format version of the saved state.
const VERSION: u32 = 1;

/// Encodes the saved signals (and saved values not claimed yet) as CBOR.
pub(crate) fn save() -> Vec<u8> {
    let mut entries = RESTORED.with_borrow(Clone::clone);
    let savers: Vec<(String, Saver)> =
        SAVERS.with_borrow(|s| s.iter().map(|(k, (_, f))| (k.clone(), f.clone())).collect());
    for (key, saver) in savers {
        if let Some(v) = saver() {
            entries.insert(key, v);
        }
    }
    let mut out = Vec::new();
    if let Err(e) = ciborium::into_writer(&(VERSION, entries), &mut out) {
        log::error!("saving state failed: {e}");
        return Vec::new();
    }
    if out.len() > 100 * 1024 {
        log::warn!(
            "saved state is {} KB; Android may refuse more than a few hundred KB",
            out.len() / 1024
        );
    }
    out
}

/// Makes saved state available to the `use_saved_signal`s that mount next.
pub(crate) fn restore(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    match ciborium::from_reader::<(u32, BTreeMap<String, ciborium::Value>), _>(bytes) {
        Ok((VERSION, entries)) => {
            log::debug!("restoring {} saved values", entries.len());
            RESTORED.with_borrow_mut(|r| r.extend(entries));
        }
        Ok((v, _)) => log::warn!("saved state has version {v}, expected {VERSION}: ignored"),
        Err(e) => log::warn!("saved state could not be read ({e}): ignored"),
    }
}

/// Forgets everything (when the `VirtualDom` is dropped). Unclaimed
/// restored values are kept for the next one, so the platform may drop
/// the old `VirtualDom` after restoring.
pub(crate) fn reset() {
    APP_STATE.with(|s| s.set(None));
    MEMORY.with_borrow_mut(Vec::clear);
    SAVERS.with_borrow_mut(HashMap::clear);
}
