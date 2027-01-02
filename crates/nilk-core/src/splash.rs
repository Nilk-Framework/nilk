//! Keeping the splash screen up until the app has something to show.
//!
//! By default the splash goes away with the app's first frame. An app that
//! loads data at start can keep it:
//!
//! ```ignore
//! let mut session = use_signal(|| None);
//! use_hook(|| {
//!     nilk::splash::hold();
//!     spawn_then(load_session(), move |s| {
//!         session.set(Some(s));
//!         nilk::splash::release();
//!     });
//! });
//! ```
//!
//! Call [`hold`] during the first render: once the first frame is on screen
//! the splash is gone and holding does nothing. A hold ends by itself after
//! [`TIME_LIMIT`], so a bug can't leave the user on the splash. Android only
//! for now: iOS draws its launch screen before the app runs, so holding it
//! needs an overlay the app draws itself.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a [`hold`] lasts if [`release`] is never called.
pub const TIME_LIMIT: Duration = Duration::from_secs(5);

/// A hold and when it started.
struct Hold(Option<Instant>);

impl Hold {
    /// Holding again keeps the first start, so a component that holds on
    /// every render can't push the time limit back.
    fn start(&mut self, now: Instant) {
        self.0.get_or_insert(now);
    }

    fn held(&mut self, now: Instant) -> bool {
        let Some(since) = self.0 else {
            return false;
        };
        if now.saturating_duration_since(since) < TIME_LIMIT {
            return true;
        }
        log::warn!("splash: not released after {TIME_LIMIT:?}, showing the app");
        self.0 = None;
        false
    }
}

// Not thread-local: a task on another thread may release, and the platform
// asks from its UI thread, which isn't the runtime's.
static HOLD: Mutex<Hold> = Mutex::new(Hold(None));

fn state() -> MutexGuard<'static, Hold> {
    HOLD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the splash screen up until [`release`], for at most
/// [`TIME_LIMIT`].
pub fn hold() {
    state().start(Instant::now());
}

/// Lets the splash screen go: the app's next frame replaces it. Does nothing
/// if it isn't held. May be called from any thread.
pub fn release() {
    state().0 = None;
}

/// Whether a [`hold`] is in force. Platforms ask before drawing the first
/// frame; tests can check it.
pub fn is_held() -> bool {
    state().held(Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hold_ends_at_the_time_limit() {
        let start = Instant::now();
        let mut hold = Hold(None);
        assert!(!hold.held(start));
        hold.start(start);
        assert!(hold.held(start + TIME_LIMIT - Duration::from_millis(1)));
        assert!(!hold.held(start + TIME_LIMIT));
        assert_eq!(hold.0, None);
    }

    #[test]
    fn holding_again_does_not_extend_the_limit() {
        let start = Instant::now();
        let mut hold = Hold(None);
        hold.start(start);
        hold.start(start + Duration::from_secs(4));
        assert!(!hold.held(start + TIME_LIMIT));
    }

    #[test]
    fn release_ends_the_hold() {
        hold();
        assert!(is_held());
        release();
        assert!(!is_held());
    }
}
