//! Panic containment for FFI entry points.

use std::backtrace::Backtrace;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Once;

/// Runs `f`, catching any panic so it never unwinds into Kotlin/Swift/ObjC.
///
/// On panic, logs an error naming `entry` and returns `fallback`. Every
/// `extern` function and every Obj-C method implemented in Rust must wrap its
/// body in this.
///
/// Limitations: the panic strategy must be `unwind` (see the workspace
/// `Cargo.toml`), and a panic raised while already unwinding still aborts.
pub fn ffi_guard<R>(entry: &'static str, fallback: R, f: impl FnOnce() -> R) -> R {
    // `AssertUnwindSafe`: after a caught panic, state touched by `f` may be
    // half-updated. That is acceptable for Phase 1; the error is logged and
    // the app keeps running.
    match panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => value,
        Err(payload) => {
            let msg = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("<non-string panic payload>");
            log::error!("panic caught at FFI boundary in `{entry}`: {msg}");
            fallback
        }
    }
}

/// Replaces the default panic hook (which writes to stderr, invisible on
/// mobile) with one that reports through the `log` crate. Call it once
/// after the logger is initialised; later calls do nothing.
pub fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        panic::set_hook(Box::new(|info| {
            // Captured only when RUST_BACKTRACE / RUST_LIB_BACKTRACE is set.
            let bt = Backtrace::capture();
            log::error!("Rust panic: {info}\nbacktrace: {bt}");
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_value_when_no_panic() {
        assert_eq!(ffi_guard("test", 0, || 42), 42);
    }

    #[test]
    fn returns_fallback_on_panic() {
        assert_eq!(ffi_guard("test", -1, || panic!("boom")), -1);
        let owned = String::from("owned boom");
        assert_eq!(ffi_guard("test", -1, move || panic!("{owned}")), -1);
    }
}
