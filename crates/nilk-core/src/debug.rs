//! Switches for debugging the renderer.

use std::cell::Cell;

thread_local! {
    // Already `const`; clippy 1.100 still flags it.
    #[allow(clippy::missing_const_for_thread_local)]
    static VIEW_FLATTENING: Cell<bool> = const { Cell::new(true) };
}

/// Turns view flattening on (the default) or off, for the `VirtualDom`s of
/// the calling thread (the UI thread on a device).
///
/// With flattening, a `Container` (or rsx `View`, `DecoratedBox`,
/// `Opacity`, `ClipRRect`, `GestureDetector`) that paints nothing, clips
/// nothing and listens to no native event gets no native view: its
/// children are placed directly in the nearest native ancestor. It gets a
/// view as soon as it needs one, and loses it when it no longer does.
/// Turning flattening off gives every such widget a view, to compare.
///
/// Applies to nodes created or updated afterwards: set it before the app
/// is mounted. Each node flattened, given a view or losing it is logged at
/// debug level.
pub fn set_view_flattening(enabled: bool) {
    VIEW_FLATTENING.with(|f| f.set(enabled));
}

/// Whether view flattening is on for this thread
/// ([`set_view_flattening`]).
pub fn view_flattening() -> bool {
    VIEW_FLATTENING.with(Cell::get)
}
