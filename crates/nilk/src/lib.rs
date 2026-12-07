//! Nilk: declarative, reactive native UI in Rust.
//!
//! ```ignore
//! use nilk::prelude::*;
//!
//! #[component]
//! fn Counter(start: i32) -> Element {
//!     let mut count = use_signal(|| start);
//!     rsx! {
//!         View {
//!             Text { "Count: {count}" }
//!             Button { label: "+1", on_tap: move |_| count += 1 }
//!             if count.get() > 5 {
//!                 Text { "That's a lot of taps" }
//!             }
//!         }
//!     }
//! }
//! ```
//!
//! # `rsx!`
//! - Built-in elements: `View { children }`, `Text { "string" }`,
//!   `Button { label, enabled, on_tap }`. Any element takes `key: value`.
//! - Any other name is a component: `Counter { start: 3 }`. Children become
//!   its `children: Element` prop.
//! - String literals interpolate like `format!`: `"Count: {count}"`.
//! - `if` / `else if` / `else`, `for pat in iter { ... }`, and
//!   `{ expr }` for any `IntoVNode` (a node, an `Option`, an iterator).
//!
//! # `#[component]`
//! Function arguments become props. `Option<T>` props are optional;
//! `#[props(default)]` and `#[props(default = expr)]` make others optional.
//! `EventHandler<T>` props accept a closure. Props must be `Clone +
//! PartialEq`; a component re-renders when its props change or a signal it
//! read changes.
//!
//! # Hooks
//! See [`use_hook`] for the rules: call hooks unconditionally, at the top
//! of the component, in the same order on every render.

pub use nilk_core::*;
pub use nilk_macros::{component, rsx};

/// Re-exported so apps can log (to Logcat / the unified log) without
/// another dependency: `nilk::log::info!(...)`.
pub use log;

pub mod prelude {
    pub use crate::{
        Element, EventHandler, IntoVNode, Memo, Signal, TapEvent, VNode, component, on_cleanup,
        rsx, untrack, use_effect, use_hook, use_memo, use_signal,
    };
}

#[doc(hidden)]
pub mod __private {
    /// Typestate: a required prop has been set.
    pub struct Set;
    /// Typestate: a required prop has not been set yet.
    pub struct Unset;
}
