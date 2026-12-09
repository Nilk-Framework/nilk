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

/// `url` for a log: its scheme and host only. The rest of a link can hold
/// secrets: a wallet's redirect, a WalletConnect pairing key, a login
/// token.
///
/// ```
/// use nilk_core::debug::redact_url;
/// assert_eq!(redact_url("notes://edit/5?token=abc"), "notes://edit/…");
/// assert_eq!(redact_url("wc:7f6e@2?symKey=587d"), "wc:…");
/// ```
pub fn redact_url(url: &str) -> String {
    let Some(colon) = url.find(':') else {
        return "…".into();
    };
    let (scheme, rest) = url.split_at(colon);
    match rest.strip_prefix("://") {
        Some(after) => {
            let host = after.split(['/', '?', '#']).next().unwrap_or("");
            if host.len() == after.len() {
                format!("{scheme}://{host}")
            } else {
                format!("{scheme}://{host}/…")
            }
        }
        None => format!("{scheme}:…"),
    }
}

/// A text a user typed, for a log: its length only (it may be a password
/// or a recovery phrase).
///
/// ```
/// assert_eq!(nilk_core::debug::redact_text("hunter2"), "<7 chars>");
/// ```
pub fn redact_text(text: &str) -> String {
    format!("<{} chars>", text.chars().count())
}
