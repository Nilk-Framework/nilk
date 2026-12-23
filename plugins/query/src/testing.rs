//! Helpers for testing code that uses queries.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::client::QueryClient;
use crate::mutation::MutationDefaults;
use crate::options::{INFINITY, QueryDefaults, Retry};

/// A clock that moves only when told, so tests can step past a
/// `stale_time` or `gc_time` without waiting.
///
/// ```ignore
/// let clock = TestClock::new();
/// let client = clock.client();            // retries off, nothing collected
/// // ...
/// clock.advance(Duration::from_secs(60)); // the data is now stale
/// ```
#[derive(Clone)]
pub struct TestClock(Rc<Cell<Instant>>);

impl Default for TestClock {
    fn default() -> Self {
        TestClock::new()
    }
}

impl TestClock {
    /// A clock stopped at the real time now.
    pub fn new() -> TestClock {
        TestClock(Rc::new(Cell::new(Instant::now())))
    }

    /// The clock's time.
    pub fn now(&self) -> Instant {
        self.0.get()
    }

    /// Moves the clock forward.
    pub fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by);
    }

    /// A client on this clock, set up for tests: failed fetches aren't
    /// retried and unused data (and finished mutations) are never
    /// collected. Override either with
    /// [`QueryClient::set_default_options`] and
    /// [`QueryClient::set_default_mutation_options`].
    pub fn client(&self) -> QueryClient {
        let clock = self.0.clone();
        QueryClient::with_clock(move || clock.get())
            .default_options(QueryDefaults::new().retry(Retry::Never).gc_time(INFINITY))
            .default_mutation_options(MutationDefaults::new().gc_time(INFINITY))
    }
}
