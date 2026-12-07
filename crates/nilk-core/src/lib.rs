//! Platform-agnostic core of Nilk.
//!
//! Platform crates (`nilk-android`, `nilk-ios`) implement [`Backend`] on top of
//! real native widgets. App code is written against [`Ctx`] only, so the
//! same code drives every platform unchanged.
//!
//! # Threading
//! Everything in this crate is single-threaded by design: [`Runtime`] holds
//! `!Send` closures and backends are expected to be `!Send`. Each platform
//! crate keeps its runtime in a `thread_local!` and calls into it only from
//! the UI thread. (See the platform crates for how that is enforced.)

pub mod demo;
mod guard;

use std::collections::HashMap;

pub use guard::{ffi_guard, install_panic_hook};

/// Opaque handle to a native view. Backends map it to their own object
/// handles (JNI `GlobalRef`, `Retained<UIView>`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ViewId(pub u64);

/// The minimal set of native-UI operations a platform must provide.
///
/// Implementations must only be used on the platform's UI thread.
pub trait Backend {
    /// The root container. In Phase 1 it stacks its children vertically.
    fn root(&self) -> ViewId;
    /// Creates a text label (not yet attached to any parent).
    fn create_label(&mut self, text: &str) -> ViewId;
    /// Creates a push button (not yet attached to any parent).
    fn create_button(&mut self, title: &str) -> ViewId;
    /// Sets the text of a label or the title of a button.
    fn set_text(&mut self, view: ViewId, text: &str);
    /// Appends `child` to `parent`.
    fn add_child(&mut self, parent: ViewId, child: ViewId);
    /// Makes the native side report taps on `view` back to Rust, where the
    /// platform crate forwards them to [`Runtime::dispatch_tap`].
    fn on_tap(&mut self, view: ViewId);
}

/// Callback run when a view is tapped. It receives the backend so it can
/// update native views without holding a reference to the backend.
pub type TapHandler = Box<dyn FnMut(&mut dyn Backend)>;

/// Entry point of a Nilk app: builds the initial UI.
pub type AppFn = fn(&mut Ctx<'_>);

/// Per-app state owned by the platform crate: the registered tap handlers.
#[derive(Default)]
pub struct Runtime {
    handlers: HashMap<ViewId, TapHandler>,
}

impl Runtime {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs `app` to build the initial UI on `backend`.
    pub fn start(&mut self, backend: &mut dyn Backend, app: AppFn) {
        let mut ctx = Ctx {
            backend,
            runtime: self,
        };
        app(&mut ctx);
    }

    /// Called by the platform crate when the native side reports a tap.
    /// Returns `false` if no handler is registered for `view`.
    pub fn dispatch_tap(&mut self, backend: &mut dyn Backend, view: ViewId) -> bool {
        match self.handlers.get_mut(&view) {
            Some(handler) => {
                handler(backend);
                true
            }
            None => {
                log::warn!("tap on {view:?} but no handler is registered");
                false
            }
        }
    }
}

/// What app code builds its UI with.
pub struct Ctx<'a> {
    backend: &'a mut dyn Backend,
    runtime: &'a mut Runtime,
}

impl Ctx<'_> {
    pub fn root(&self) -> ViewId {
        self.backend.root()
    }

    pub fn label(&mut self, text: &str) -> ViewId {
        self.backend.create_label(text)
    }

    pub fn button(&mut self, title: &str) -> ViewId {
        self.backend.create_button(title)
    }

    pub fn set_text(&mut self, view: ViewId, text: &str) {
        self.backend.set_text(view, text);
    }

    pub fn add_child(&mut self, parent: ViewId, child: ViewId) {
        self.backend.add_child(parent, child);
    }

    /// Registers `handler` to run whenever `view` is tapped. Replaces any
    /// handler previously registered for `view`.
    pub fn on_tap(&mut self, view: ViewId, handler: impl FnMut(&mut dyn Backend) + 'static) {
        self.backend.on_tap(view);
        self.runtime.handlers.insert(view, Box::new(handler));
    }
}

#[cfg(test)]
pub(crate) mod mock {
    use super::*;

    /// In-memory backend for unit tests.
    #[derive(Default)]
    pub struct MockBackend {
        pub texts: HashMap<ViewId, String>,
        pub children: Vec<(ViewId, ViewId)>,
        pub tappable: Vec<ViewId>,
        next: u64,
    }

    impl MockBackend {
        fn alloc(&mut self, text: &str) -> ViewId {
            self.next += 1;
            let id = ViewId(self.next);
            self.texts.insert(id, text.to_owned());
            id
        }
    }

    impl Backend for MockBackend {
        fn root(&self) -> ViewId {
            ViewId(0)
        }
        fn create_label(&mut self, text: &str) -> ViewId {
            self.alloc(text)
        }
        fn create_button(&mut self, title: &str) -> ViewId {
            self.alloc(title)
        }
        fn set_text(&mut self, view: ViewId, text: &str) {
            self.texts.insert(view, text.to_owned());
        }
        fn add_child(&mut self, parent: ViewId, child: ViewId) {
            self.children.push((parent, child));
        }
        fn on_tap(&mut self, view: ViewId) {
            self.tappable.push(view);
        }
    }
}
