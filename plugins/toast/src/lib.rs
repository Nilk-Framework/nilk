//! Toasts (snackbars): short, non-blocking messages with an optional action.
//!
//! ```ignore
//! use nilk_toast::{Toast, use_toast};
//!
//! #[component]
//! fn MyView() -> Widget {
//!     let toast = use_toast();
//!     let on_copy = move |_| {
//!         toast.show("Copied");
//!     };
//!     let on_delete = move |_| {
//!         toast.show(
//!             Toast::new("Message deleted")
//!                 .duration_secs(4)
//!                 .action("Undo", move || restore()),
//!         );
//!     };
//!     ui! { /* … */ }
//! }
//! ```
//!
//! One toast is visible at a time; new ones queue behind it. Swipe or wait
//! to dismiss. The default duration is 3 seconds; `0` keeps the toast until
//! the user dismisses it. Screen readers announce the message.
//!
//! **Android**: a Snackbar-style overlay drawn with platform views (not the
//! system `Toast`, so it supports an action), with no AndroidX or Material
//! dependency.
//! **iOS**: a Nilk-drawn overlay that slides in above the safe area.

use nilk::plugin::{Channel, PluginError};
use nilk::prelude::*;
use serde::Serialize;

const CHANNEL: Channel = Channel::new("nilk.toast");

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// A toast message.
///
/// Pass a `&str` or `String` to [`ToastHandle::show`] for the simple case,
/// or build a `Toast` for duration and action control.
#[derive(Clone, Debug, Serialize)]
pub struct Toast {
    message: String,
    /// Seconds to show the toast. 0 = until dismissed.
    #[serde(rename = "duration_secs")]
    duration_secs: u32,
    /// Label of the action button, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    action_label: Option<String>,
    /// Internal id used to route the action callback back.
    #[serde(skip_serializing_if = "Option::is_none")]
    action_id: Option<u64>,
}

impl Toast {
    pub fn new(message: impl Into<String>) -> Self {
        Toast {
            message: message.into(),
            duration_secs: 3,
            action_label: None,
            action_id: None,
        }
    }

    /// Override the display duration in seconds. `0` keeps it until dismissed.
    pub fn duration_secs(mut self, secs: u32) -> Self {
        self.duration_secs = secs;
        self
    }

    /// Add an action button with `label`. `f` is called on the UI thread when
    /// the user taps it.
    ///
    /// The action may capture signals. Build the toast on the UI thread (in
    /// an event handler or a component), and call [`use_toast`] in a mounted
    /// component so the tap reaches it.
    pub fn action(mut self, label: impl Into<String>, f: impl Fn() + 'static) -> Self {
        let id = next_action_id();
        self.action_label = Some(label.into());
        self.action_id = Some(id);
        store_action(id, Rc::new(f));
        self
    }
}

impl From<&str> for Toast {
    fn from(s: &str) -> Self {
        Toast::new(s)
    }
}

impl From<String> for Toast {
    fn from(s: String) -> Self {
        Toast::new(s)
    }
}

// ---------------------------------------------------------------------------
// Action registry
// ---------------------------------------------------------------------------

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

// Actions are stored on the thread that built the toast and run on the UI
// thread, where `use_toast`'s listener runs: build toasts with actions there.
thread_local! {
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
    static ACTIONS: RefCell<HashMap<u64, Rc<dyn Fn()>>> = RefCell::new(HashMap::new());
}

fn next_action_id() -> u64 {
    NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    })
}

fn store_action(id: u64, f: Rc<dyn Fn()>) {
    ACTIONS.with(|a| a.borrow_mut().insert(id, f));
}

/// Takes the action out of the registry: each toast's action runs at most once.
fn take_action(id: u64) -> Option<Rc<dyn Fn()>> {
    ACTIONS.with(|a| a.borrow_mut().remove(&id))
}

// ---------------------------------------------------------------------------
// Hook
// ---------------------------------------------------------------------------

/// A handle returned by [`use_toast`] that queues toasts from any handler.
#[derive(Clone, Copy)]
pub struct ToastHandle {
    _private: (),
}

impl ToastHandle {
    /// Show a toast. Pass a `&str`/`String` for a simple message, or a
    /// [`Toast`] for custom duration or an action.
    pub fn show(&self, toast: impl Into<Toast>) {
        let t = toast.into();
        // Fire-and-forget: errors just mean no native platform (tests use MockPlatform).
        let _ = nilk::spawn(async move {
            let _: Result<(), PluginError> = CHANNEL.call("show", &t).await;
        });
    }

    /// Dismiss the currently visible toast immediately.
    pub fn dismiss(&self) {
        let _ = nilk::spawn(async move {
            let _: Result<(), PluginError> = CHANNEL.call("dismiss", &()).await;
        });
    }
}

/// Returns a [`ToastHandle`] for showing toasts from any event handler.
///
/// The handle is stable across re-renders — it's safe to capture in closures.
/// Sets up a listener for action taps from the native side.
pub fn use_toast() -> ToastHandle {
    // The native side reports a tapped action, and drops one that timed out
    // or was dismissed, by the id the toast carried.
    use_hook(|| {
        (
            CHANNEL.listen("action_tapped", |id: u64| {
                if let Some(f) = take_action(id) {
                    f();
                }
            }),
            CHANNEL.listen("action_dropped", |id: u64| {
                take_action(id);
            }),
        )
    });
    ToastHandle { _private: () }
}

// ---------------------------------------------------------------------------
// Low-level: show without a hook (for use outside components)
// ---------------------------------------------------------------------------

/// Show a toast outside a component (e.g. from an async task). Prefer
/// [`use_toast`] inside components.
pub fn show(toast: impl Into<Toast>) -> nilk::plugin::Call<()> {
    CHANNEL.call("show", &toast.into())
}

/// Dismiss the current toast outside a component.
pub fn dismiss() -> nilk::plugin::Call<()> {
    CHANNEL.call("dismiss", &())
}
