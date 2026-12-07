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

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::panic::Location;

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
    /// The window metrics of the running `VirtualDom`.
    #[allow(clippy::missing_const_for_thread_local)]
    static WINDOW: Cell<Option<Signal<WindowMetrics>>> = const { Cell::new(None) };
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
    use_window().safe_area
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
