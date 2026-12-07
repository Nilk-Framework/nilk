//! The Phase 1 demo app: a label and a button that counts taps.
//!
//! It is written only against [`Ctx`], so the same code runs on every
//! platform.

use crate::{Backend, Ctx};

/// Text shown before the first tap.
pub const INITIAL_TEXT: &str = "Tap the button";

pub fn hello(ctx: &mut Ctx<'_>) {
    log::info!("hello demo: building UI");

    let root = ctx.root();
    let label = ctx.label(INITIAL_TEXT);
    let button = ctx.button("Tap me");
    ctx.add_child(root, label);
    ctx.add_child(root, button);

    let mut count: u32 = 0;
    ctx.on_tap(button, move |backend: &mut dyn Backend| {
        count += 1;
        log::info!("button tapped, count = {count}");
        backend.set_text(label, &format!("Tapped {count} times"));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Runtime;
    use crate::mock::MockBackend;

    #[test]
    fn builds_ui_and_counts_taps() {
        let mut backend = MockBackend::default();
        let mut rt = Runtime::new();
        rt.start(&mut backend, hello);

        let root = backend.root();
        assert_eq!(backend.children.len(), 2);
        let (_, label) = backend.children[0];
        let (_, button) = backend.children[1];
        assert!(backend.children.iter().all(|(p, _)| *p == root));
        assert_eq!(backend.texts[&label], INITIAL_TEXT);
        assert_eq!(backend.tappable, vec![button]);

        assert!(rt.dispatch_tap(&mut backend, button));
        assert_eq!(backend.texts[&label], "Tapped 1 times");
        assert!(rt.dispatch_tap(&mut backend, button));
        assert_eq!(backend.texts[&label], "Tapped 2 times");

        // Taps on views without a handler are ignored.
        assert!(!rt.dispatch_tap(&mut backend, label));
        assert_eq!(backend.texts[&label], "Tapped 2 times");
    }
}
