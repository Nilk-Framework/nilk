//! Performance counters for benchmarks (feature `bench`).
//!
//! The core counts flushes, component renders, layout passes, text
//! measurements, native views and events; each backend counts its own
//! native calls and the bytes it passes with them ([`native_call`]). Without
//! the feature every function here does nothing and [`snapshot`] returns
//! zeros, so the counters cost nothing in normal builds.
//!
//! What counts as a native call: one call from Rust into the platform's
//! UI code. On Android that is one JNI call into the Kotlin runtime (the
//! JNI calls that only build its arguments, like `NewStringUTF`, are not
//! counted); on iOS, one backend operation (its `msg_send`s together); in
//! the mock backend, one recorded op. Bytes are the payload: strings as
//! UTF-8, arrays at their element size, and 8 per other argument.

#[cfg(feature = "bench")]
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The counters at one moment. Subtract two snapshots for the work done in
/// between.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// `VirtualDom::flush` calls that did work.
    pub flushes: u64,
    /// Time spent in those flushes, in nanoseconds.
    pub flush_ns: u64,
    /// Component renders (first renders and re-renders).
    pub renders: u64,
    /// Layout passes (Taffy runs).
    pub layouts: u64,
    /// Time spent in layout passes, measurement included, in nanoseconds.
    pub layout_ns: u64,
    /// Text measurements that reached the backend (cache misses).
    pub measures: u64,
    /// Calls from Rust into the platform's UI code.
    pub native_calls: u64,
    /// Bytes passed with those calls.
    pub native_bytes: u64,
    /// Events from the platform (taps, text changes, scrolls, ...).
    pub events: u64,
    /// Native views created.
    pub views_created: u64,
    /// Native views destroyed.
    pub views_destroyed: u64,
}

impl Snapshot {
    /// Native views alive now (when taken from the start of the app).
    pub fn live_views(&self) -> u64 {
        self.views_created.saturating_sub(self.views_destroyed)
    }

    /// The work done between `earlier` and `self`.
    pub fn since(&self, earlier: &Snapshot) -> Snapshot {
        Snapshot {
            flushes: self.flushes - earlier.flushes,
            flush_ns: self.flush_ns - earlier.flush_ns,
            renders: self.renders - earlier.renders,
            layouts: self.layouts - earlier.layouts,
            layout_ns: self.layout_ns - earlier.layout_ns,
            measures: self.measures - earlier.measures,
            native_calls: self.native_calls - earlier.native_calls,
            native_bytes: self.native_bytes - earlier.native_bytes,
            events: self.events - earlier.events,
            views_created: self.views_created - earlier.views_created,
            views_destroyed: self.views_destroyed - earlier.views_destroyed,
        }
    }
}

/// Whether the counters are compiled in (feature `bench`).
pub const ENABLED: bool = cfg!(feature = "bench");

#[cfg(feature = "bench")]
pub(crate) mod counters {
    use super::AtomicU64;
    pub static FLUSHES: AtomicU64 = AtomicU64::new(0);
    pub static FLUSH_NS: AtomicU64 = AtomicU64::new(0);
    pub static RENDERS: AtomicU64 = AtomicU64::new(0);
    pub static LAYOUTS: AtomicU64 = AtomicU64::new(0);
    pub static LAYOUT_NS: AtomicU64 = AtomicU64::new(0);
    pub static MEASURES: AtomicU64 = AtomicU64::new(0);
    pub static NATIVE_CALLS: AtomicU64 = AtomicU64::new(0);
    pub static NATIVE_BYTES: AtomicU64 = AtomicU64::new(0);
    pub static EVENTS: AtomicU64 = AtomicU64::new(0);
    pub static VIEWS_CREATED: AtomicU64 = AtomicU64::new(0);
    pub static VIEWS_DESTROYED: AtomicU64 = AtomicU64::new(0);
}

/// The counters now.
pub fn snapshot() -> Snapshot {
    #[cfg(feature = "bench")]
    {
        use counters::*;
        Snapshot {
            flushes: FLUSHES.load(Relaxed),
            flush_ns: FLUSH_NS.load(Relaxed),
            renders: RENDERS.load(Relaxed),
            layouts: LAYOUTS.load(Relaxed),
            layout_ns: LAYOUT_NS.load(Relaxed),
            measures: MEASURES.load(Relaxed),
            native_calls: NATIVE_CALLS.load(Relaxed),
            native_bytes: NATIVE_BYTES.load(Relaxed),
            events: EVENTS.load(Relaxed),
            views_created: VIEWS_CREATED.load(Relaxed),
            views_destroyed: VIEWS_DESTROYED.load(Relaxed),
        }
    }
    #[cfg(not(feature = "bench"))]
    Snapshot::default()
}

/// Counts one call into the platform's UI code carrying `bytes` of payload.
/// Backends call it; it does nothing without the `bench` feature.
#[inline]
pub fn native_call(bytes: usize) {
    #[cfg(feature = "bench")]
    {
        counters::NATIVE_CALLS.fetch_add(1, Relaxed);
        counters::NATIVE_BYTES.fetch_add(bytes as u64, Relaxed);
    }
    #[cfg(not(feature = "bench"))]
    let _ = bytes;
}

/// Adds `bytes` of payload to the current native call (for payloads built
/// in several steps). Does nothing without the `bench` feature.
#[inline]
pub fn native_bytes(bytes: usize) {
    #[cfg(feature = "bench")]
    counters::NATIVE_BYTES.fetch_add(bytes as u64, Relaxed);
    #[cfg(not(feature = "bench"))]
    let _ = bytes;
}

#[cfg(feature = "bench")]
#[inline]
pub(crate) fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Relaxed);
}

#[cfg(feature = "bench")]
#[inline]
pub(crate) fn add_ns(counter: &AtomicU64, since: std::time::Instant) {
    counter.fetch_add(since.elapsed().as_nanos() as u64, Relaxed);
}

/// A timer for a counter: `Some(Instant)` only with the `bench` feature.
#[inline]
pub(crate) fn start() -> Option<std::time::Instant> {
    #[cfg(feature = "bench")]
    return Some(std::time::Instant::now());
    #[cfg(not(feature = "bench"))]
    None
}

macro_rules! count {
    ($name:ident) => {{
        #[cfg(feature = "bench")]
        crate::stats::bump(&crate::stats::counters::$name);
    }};
}

macro_rules! time {
    ($name:ident, $start:expr) => {{
        #[cfg(feature = "bench")]
        if let Some(s) = $start {
            crate::stats::add_ns(&crate::stats::counters::$name, s);
        }
        #[cfg(not(feature = "bench"))]
        let _ = $start;
    }};
}

pub(crate) use {count, time};
