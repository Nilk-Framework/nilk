//! Proof that the user just did something: a [`UserAction`] exists only
//! while a handler for a press, tap or submitted text runs. APIs that must
//! not act on their own (signing a transaction, say) take one, so code that
//! runs from a timer, an effect or a background task can't call them.

use std::cell::Cell;
use std::marker::PhantomData;

use crate::backend::EventKind;

// The initializers are already `const`; clippy 1.100 still flags them on
// Android.
thread_local! {
    /// The serial of the user event being handled, or 0.
    #[allow(clippy::missing_const_for_thread_local)]
    static CURRENT: Cell<u64> = const { Cell::new(0) };
    /// The last serial given out.
    #[allow(clippy::missing_const_for_thread_local)]
    static SERIAL: Cell<u64> = const { Cell::new(0) };
}

/// A press, tap or submitted text being handled right now.
///
/// Get one with [`UserAction::current`] at the start of an event handler
/// and pass it on; it is valid until that handler returns. It is not
/// `Clone`, `Send` or `Sync`, and one kept for later no longer
/// [`is_current`](Self::is_current).
///
/// ```ignore
/// Button(label: "Sign", on_pressed: move |_| {
///     let Some(action) = UserAction::current() else { return };
///     spawn_then(wallet.sign(action, request.clone()), move |r| result.set(Some(r)));
/// })
/// ```
#[derive(Debug)]
pub struct UserAction {
    serial: u64,
    _not_send: PhantomData<*const ()>,
}

impl UserAction {
    /// The user event being handled, or `None` outside one (in a render,
    /// an effect, a task's callback, or a handler for scrolling, layout or
    /// text being typed).
    pub fn current() -> Option<UserAction> {
        let serial = CURRENT.get();
        (serial != 0).then_some(UserAction {
            serial,
            _not_send: PhantomData,
        })
    }

    /// Whether the event this was made for is still being handled.
    pub fn is_current(&self) -> bool {
        self.serial == CURRENT.get()
    }
}

/// Whether an event of `kind` is something the user did on purpose: a
/// press, a tap or a submitted text (not scrolling, dragging or typing).
pub(crate) fn is_user_action(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Press
            | EventKind::Tap
            | EventKind::DoubleTap
            | EventKind::LongPress
            | EventKind::TextSubmitted
    )
}

/// Runs `f` as the handler of a user event of `kind`: [`UserAction::current`]
/// returns one inside it (if `kind` is a user action).
pub(crate) fn handling<R>(kind: EventKind, f: impl FnOnce() -> R) -> R {
    if !is_user_action(kind) {
        return f();
    }
    let serial = SERIAL.get() + 1;
    SERIAL.set(serial);
    let outer = CURRENT.replace(serial);
    struct Restore(u64);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.set(self.0);
        }
    }
    let _restore = Restore(outer);
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exists_only_while_a_user_event_is_handled() {
        assert!(UserAction::current().is_none());
        let kept = handling(EventKind::Press, || {
            let action = UserAction::current().expect("in a press handler");
            assert!(action.is_current());
            action
        });
        assert!(!kept.is_current());
        assert!(UserAction::current().is_none());
        handling(EventKind::Scroll, || {
            assert!(UserAction::current().is_none())
        });
        handling(EventKind::TextChanged, || {
            assert!(UserAction::current().is_none())
        });
    }

    #[test]
    fn one_from_an_earlier_event_is_not_current_in_a_later_one() {
        let first = handling(EventKind::Tap, || UserAction::current().unwrap());
        handling(EventKind::Tap, || assert!(!first.is_current()));
    }
}
