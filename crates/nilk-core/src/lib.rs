//! Core runtime of Nilk: reactive state, components, the virtual tree,
//! diffing and the scheduler. Platform-agnostic: everything native goes
//! through [`Backend`].
//!
//! # Threading
//! Single-threaded by design. All reactive state is thread-local and every
//! handle is `!Send`; platforms drive a [`VirtualDom`] from their UI thread.

#![forbid(unsafe_code)]

mod arena;
mod backend;
mod guard;
mod hooks;
mod reactive;
mod vdom;
mod vnode;

pub use backend::{Backend, EventKind, NodeId, NodeKind, PropValue};
pub use guard::{ffi_guard, install_panic_hook};
pub use hooks::{use_effect, use_hook, use_memo, use_signal};
pub use reactive::{Memo, ScopeId, Signal, create_effect, on_cleanup, untrack};
pub use vdom::VirtualDom;
pub use vnode::{
    Element, EmptyBuilder, Event, EventHandler, IntoVNode, Properties, TapEvent, VNode, component,
    elements, fc_to_builder,
};
