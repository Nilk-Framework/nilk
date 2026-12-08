//! Hooks: per-component state stored by call order.
//!
//! # Rules
//! 1. Call hooks only at the top level of a component's render function,
//!    never inside `if`, loops, closures or event handlers.
//! 2. Call them in the same order on every render.
//! 3. Don't call hooks inside a hook's initialiser closure.
//!
//! Each hook slot records the source location it was created from; calling
//! hooks in a different order panics with both locations.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::Location;
use std::rc::Rc;

use crate::layout::EdgeInsets;
use crate::reactive::{Memo, ScopeId, Signal, create_effect};
use crate::vdom::WindowMetrics;

pub(crate) struct HookSlot {
    value: Box<dyn Any>,
    location: &'static Location<'static>,
}

struct Frame {
    scope: ScopeId,
    hooks: Vec<HookSlot>,
    index: usize,
    first_render: bool,
}

thread_local! {
    // Already `const`; clippy 1.100 still flags it.
    #[allow(clippy::missing_const_for_thread_local)]
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    /// Each mounted component's parent, and the context values it
    /// provides (see [`provide_context`]).
    #[allow(clippy::missing_const_for_thread_local)]
    static CONTEXTS: RefCell<HashMap<ScopeId, ScopeContext>> = RefCell::new(HashMap::new());
    /// The window metrics of the running `VirtualDom`.
    #[allow(clippy::missing_const_for_thread_local)]
    static WINDOW: Cell<Option<Signal<WindowMetrics>>> = const { Cell::new(None) };
}

#[derive(Default)]
struct ScopeContext {
    parent: Option<ScopeId>,
    values: HashMap<TypeId, Box<dyn Any>>,
    /// Back handlers: registration number, whether the screen is shown,
    /// the handler, and what it would do (`None`: unknown, an app's own).
    back: Vec<(u64, Option<ShownFn>, BackFn, Option<PredictFn>)>,
}

/// Whether the screen a back handler is in is shown.
pub(crate) type ShownFn = Rc<dyn Fn() -> bool>;
pub(crate) type BackFn = Rc<RefCell<dyn FnMut() -> bool>>;
/// What a navigator's back handler would do: pop this navigator node, or
/// nothing (`None`: it can't pop, back goes on to the next handler).
pub(crate) type PredictFn = Rc<dyn Fn() -> Option<crate::NodeId>>;

pub(crate) fn add_back_handler(
    scope: ScopeId,
    shown: Option<ShownFn>,
    f: BackFn,
    predict: Option<PredictFn>,
) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    CONTEXTS.with_borrow_mut(|c| {
        c.entry(scope)
            .or_default()
            .back
            .push((n, shown, f, predict))
    });
}

/// The back handlers of shown screens: deepest component first, then the
/// latest registered.
pub(crate) fn back_handlers() -> Vec<(BackFn, Option<PredictFn>)> {
    CONTEXTS.with_borrow(|c| {
        let depth = |mut s: ScopeId| {
            let mut d = 0;
            while let Some(p) = c.get(&s).and_then(|x| x.parent) {
                d += 1;
                s = p;
            }
            d
        };
        let mut all: Vec<(usize, u64, BackFn, Option<PredictFn>)> = c
            .iter()
            .flat_map(|(scope, ctx)| {
                ctx.back
                    .iter()
                    .filter(|(_, shown, _, _)| shown.as_ref().is_none_or(|f| f()))
                    .map(move |(n, _, f, p)| (*scope, *n, f.clone(), p.clone()))
            })
            .map(|(scope, n, f, p)| (depth(scope), n, f, p))
            .collect();
        all.sort_by_key(|(depth, n, _, _)| std::cmp::Reverse((*depth, *n)));
        all.into_iter().map(|(_, _, f, p)| (f, p)).collect()
    })
}

/// A component was mounted under `parent`.
pub(crate) fn scope_created(scope: ScopeId, parent: Option<ScopeId>) {
    CONTEXTS.with_borrow_mut(|c| {
        c.insert(
            scope,
            ScopeContext {
                parent,
                ..ScopeContext::default()
            },
        )
    });
}

/// A component was unmounted: its context values are dropped.
pub(crate) fn scope_removed(scope: ScopeId) {
    // Dropped outside the borrow: a value's `Drop` may use contexts.
    let removed = CONTEXTS.try_with(|c| c.borrow_mut().remove(&scope));
    drop(removed);
}

/// Forgets every scope (the `VirtualDom` is gone).
pub(crate) fn reset_contexts() {
    let all = CONTEXTS.try_with(|c| std::mem::take(&mut *c.borrow_mut()));
    drop(all);
}

pub(crate) fn current_scope(what: &str) -> ScopeId {
    FRAMES.with_borrow(|frames| {
        frames
            .last()
            .unwrap_or_else(|| panic!("{what} can only be called while a component renders"))
            .scope
    })
}

/// Makes `value` available to this component and every component below it,
/// through [`use_context`]. Calling it again with a value of the same type
/// replaces it; components that already read the old value keep it until
/// they render again, so provide a [`Signal`] (or a struct of them) for
/// values that change.
///
/// ```ignore
/// #[component]
/// fn App() -> Widget {
///     provide_context(Theme { accent: Colors::INDIGO });
///     ui! { Home() }
/// }
/// ```
pub fn provide_context<T: Clone + 'static>(value: T) {
    let scope = current_scope("provide_context");
    CONTEXTS.with_borrow_mut(|c| {
        c.entry(scope)
            .or_default()
            .values
            .insert(TypeId::of::<T>(), Box::new(value));
    });
}

/// The nearest value of type `T` provided by this component or one above
/// it ([`provide_context`]), or `None`. Like other hooks, call it while
/// rendering, and keep what it returns for event handlers.
pub fn use_context<T: Clone + 'static>() -> Option<T> {
    let mut scope = Some(current_scope("use_context"));
    CONTEXTS.with_borrow(|c| {
        while let Some(s) = scope {
            let ctx = c.get(&s)?;
            if let Some(v) = ctx.values.get(&TypeId::of::<T>()) {
                return v.downcast_ref::<T>().cloned();
            }
            scope = ctx.parent;
        }
        None
    })
}

pub(crate) fn set_window_signal(signal: Option<Signal<WindowMetrics>>) {
    WINDOW.with(|w| w.set(signal));
}

/// The window the app is shown in: size, scale (density), safe area and
/// orientation. Reading it subscribes the component, which then re-renders
/// when the window changes (e.g. on rotation). Unlike other hooks it may be
/// called anywhere, including conditionally.
pub fn use_window() -> WindowMetrics {
    WINDOW.with(Cell::get).map(|w| w.get()).unwrap_or_default()
}

/// The insets covered by system UI (status bar, notch, home indicator); see
/// [`use_window`].
pub fn use_safe_area() -> EdgeInsets {
    crate::navigation::safe_area(use_window().safe_area)
}

/// Makes the hooks of `scope` available to the render function `f`, and
/// returns them afterwards.
pub(crate) fn with_hooks<R>(
    scope: ScopeId,
    hooks: Vec<HookSlot>,
    first_render: bool,
    f: impl FnOnce() -> R,
) -> (R, Vec<HookSlot>) {
    FRAMES.with_borrow_mut(|frames| {
        frames.push(Frame {
            scope,
            hooks,
            index: 0,
            first_render,
        })
    });
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            if std::thread::panicking() {
                let _ = FRAMES.try_with(|f| f.borrow_mut().pop());
            }
        }
    }
    let guard = Pop;
    let result = f();
    std::mem::forget(guard);
    let frame = FRAMES
        .with_borrow_mut(|f| f.pop())
        .expect("hook frame missing");
    if !frame.first_render && frame.index != frame.hooks.len() {
        panic!(
            "component called {} hooks, but {} on its previous render; \
             hooks must not be called conditionally",
            frame.index,
            frame.hooks.len()
        );
    }
    (result, frame.hooks)
}

/// The primitive hook: returns the value `init` produced on the first
/// render, on every render. `T` is typically a `Copy` handle.
#[track_caller]
pub fn use_hook<T: Clone + 'static>(init: impl FnOnce() -> T) -> T {
    let location = Location::caller();
    let existing = FRAMES.with_borrow_mut(|frames| {
        let frame = frames
            .last_mut()
            .expect("hooks can only be called while a component renders");
        let index = frame.index;
        frame.index += 1;
        match frame.hooks.get(index) {
            Some(slot) => {
                if slot.location != location {
                    panic!(
                        "hook order changed in {:?}: hook #{index} was created at {} \
                         but is now called from {location}; hooks must be called \
                         in the same order on every render",
                        frame.scope, slot.location
                    );
                }
                Some(
                    slot.value
                        .downcast_ref::<T>()
                        .expect("hook type changed between renders")
                        .clone(),
                )
            }
            None if frame.first_render => None,
            None => panic!(
                "component called more hooks than on its first render (new hook at \
                 {location}); hooks must not be called conditionally"
            ),
        }
    });
    if let Some(value) = existing {
        return value;
    }
    // No borrow is held while `init` runs.
    let value = init();
    FRAMES.with_borrow_mut(|frames| {
        frames
            .last_mut()
            .expect("hook frame missing")
            .hooks
            .push(HookSlot {
                value: Box::new(value.clone()),
                location,
            })
    });
    value
}

/// Local reactive state. `init` runs on the first render only.
#[track_caller]
pub fn use_signal<T: 'static>(init: impl FnOnce() -> T) -> Signal<T> {
    use_hook(|| Signal::new(init()))
}

/// A derived value. The closure is captured on the first render only, so
/// read changing inputs through signals (not plain props).
#[track_caller]
pub fn use_memo<T: PartialEq + 'static>(compute: impl FnMut() -> T + 'static) -> Memo<T> {
    use_hook(|| Memo::new(compute))
}

/// A side effect that runs after the component mounts, and again after any
/// update in which a signal it read changed. Register cleanup with
/// [`on_cleanup`](crate::on_cleanup) inside it; cleanups run before the
/// next run and when the component unmounts. The closure is captured on the
/// first render only.
#[track_caller]
pub fn use_effect(f: impl FnMut() + 'static) {
    use_hook(|| create_effect(f));
}
