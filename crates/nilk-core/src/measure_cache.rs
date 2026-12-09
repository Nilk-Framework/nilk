//! Measurements of controls and screens for a core that runs on another
//! thread than the platform's views.
//!
//! [`Backend::measure_node`](crate::Backend::measure_node) and
//! [`Backend::screen_insets`](crate::Backend::screen_insets) read live
//! native views, which only the platform's main thread may touch. A backend
//! whose core runs on its own thread answers them from a [`MeasureCache`]
//! instead:
//!
//! 1. A call the cache can't answer returns a stand-in (the size the node
//!    had before it changed, or at another width; else zero) and is noted.
//! 2. With the next buffer, the backend sends the noted requests
//!    ([`take_wanted`](MeasureCache::take_wanted)); the platform measures
//!    them after applying the buffer, on its main thread, and sends the
//!    results back.
//! 3. The backend stores them ([`set_size`](MeasureCache::set_size),
//!    [`set_insets`](MeasureCache::set_insets)), tells the core about the
//!    ones that differ from the stand-in
//!    ([`VirtualDom::native_size_changed`](crate::VirtualDom::native_size_changed),
//!    [`VirtualDom::screen_insets_changed`](crate::VirtualDom::screen_insets_changed))
//!    and flushes.
//!
//! The core tells the backend when an answer no longer holds
//! ([`Backend::forget_measure`](crate::Backend::forget_measure)), which
//! calls [`forget`](MeasureCache::forget).

use std::collections::HashMap;

use crate::{EdgeInsets, NodeId, Size};

/// See the [module documentation](self).
#[derive(Default)]
pub struct MeasureCache {
    sizes: HashMap<(NodeId, Option<u32>), Size>,
    /// Sizes forgotten because the node changed: its stand-in until the
    /// new size arrives.
    stale_sizes: HashMap<NodeId, Size>,
    /// Each screen's insets, and the key (the safe area's top and bottom)
    /// they were measured for.
    insets: HashMap<NodeId, ([u32; 2], EdgeInsets)>,
    stale_insets: HashMap<NodeId, EdgeInsets>,
    wanted_sizes: Vec<(NodeId, Option<f32>)>,
    wanted_insets: Vec<NodeId>,
}

impl MeasureCache {
    pub fn new() -> MeasureCache {
        MeasureCache::default()
    }

    /// The natural size of control `node` at most `max_width` wide, if
    /// measured; else a stand-in, and the request is noted.
    pub fn size(&mut self, node: NodeId, max_width: Option<f32>) -> Size {
        if let Some(size) = self.sizes.get(&(node, max_width.map(f32::to_bits))) {
            return *size;
        }
        if !self.wanted_sizes.contains(&(node, max_width)) {
            self.wanted_sizes.push((node, max_width));
        }
        self.sizes
            .iter()
            .find(|((n, _), _)| *n == node)
            .map(|(_, s)| *s)
            .or_else(|| self.stale_sizes.get(&node).copied())
            .unwrap_or(Size::ZERO)
    }

    /// The insets of `screen` measured for `key` (whatever else they
    /// depend on: the safe area), if measured; else a stand-in, and the
    /// request is noted.
    pub fn insets(&mut self, screen: NodeId, key: [f32; 2]) -> EdgeInsets {
        match self.insets.get(&screen) {
            Some((k, insets)) if *k == key.map(f32::to_bits) => return *insets,
            Some((_, insets)) => {
                let insets = *insets;
                self.stale_insets.insert(screen, insets);
                self.insets.remove(&screen);
            }
            None => {}
        }
        if !self.wanted_insets.contains(&screen) {
            self.wanted_insets.push(screen);
        }
        self.stale_insets
            .get(&screen)
            .copied()
            .unwrap_or(EdgeInsets::ZERO)
    }

    /// Drops what is known about `node`: it changed (its last answers stand
    /// in until new ones arrive) or was `destroyed`.
    pub fn forget(&mut self, node: NodeId, destroyed: bool) {
        let mut stale = None;
        self.sizes.retain(|(n, _), s| {
            if *n == node {
                stale = Some(*s);
            }
            *n != node
        });
        let insets = self.insets.remove(&node).map(|(_, i)| i);
        if destroyed {
            self.stale_sizes.remove(&node);
            self.stale_insets.remove(&node);
            self.wanted_sizes.retain(|(n, _)| *n != node);
            self.wanted_insets.retain(|n| *n != node);
            return;
        }
        if let Some(s) = stale {
            self.stale_sizes.insert(node, s);
        }
        if let Some(i) = insets {
            self.stale_insets.insert(node, i);
        }
    }

    /// Whether every request was answered: what was laid out is final.
    pub fn is_complete(&self) -> bool {
        self.wanted_sizes.is_empty() && self.wanted_insets.is_empty()
    }

    /// The requests noted since the last call: controls with a width, and
    /// screens.
    pub fn take_wanted(&mut self) -> (Vec<(NodeId, Option<f32>)>, Vec<NodeId>) {
        (
            std::mem::take(&mut self.wanted_sizes),
            std::mem::take(&mut self.wanted_insets),
        )
    }

    /// Stores a measured size. `true` if it differs from the stand-in the
    /// core was given: the node must be laid out again.
    pub fn set_size(&mut self, node: NodeId, max_width: Option<f32>, size: Size) -> bool {
        let guessed = self
            .stale_sizes
            .remove(&node)
            .or_else(|| {
                self.sizes
                    .iter()
                    .find(|((n, _), _)| *n == node)
                    .map(|(_, s)| *s)
            })
            .unwrap_or(Size::ZERO);
        self.sizes.insert((node, max_width.map(f32::to_bits)), size);
        guessed != size
    }

    /// Stores measured insets for `key`. `true` if they differ from the
    /// stand-in.
    pub fn set_insets(&mut self, screen: NodeId, key: [f32; 2], insets: EdgeInsets) -> bool {
        let guessed = self
            .stale_insets
            .remove(&screen)
            .unwrap_or(EdgeInsets::ZERO);
        self.insets.insert(screen, (key.map(f32::to_bits), insets));
        guessed != insets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: NodeId = NodeId(7);

    #[test]
    fn unknown_sizes_are_requested_once_and_stand_in_as_zero() {
        let mut c = MeasureCache::new();
        assert_eq!(c.size(N, Some(100.0)), Size::ZERO);
        assert_eq!(c.size(N, Some(100.0)), Size::ZERO);
        assert!(!c.is_complete());
        assert_eq!(c.take_wanted(), (vec![(N, Some(100.0))], vec![]));
        assert!(c.set_size(N, Some(100.0), Size::new(40, 20)));
        assert_eq!(c.size(N, Some(100.0)), Size::new(40, 20));
        assert!(c.is_complete());
    }

    #[test]
    fn a_changed_node_keeps_its_old_size_until_measured() {
        let mut c = MeasureCache::new();
        c.size(N, None);
        c.take_wanted();
        c.set_size(N, None, Size::new(40, 20));
        c.forget(N, false);
        assert_eq!(c.size(N, None), Size::new(40, 20), "stands in");
        c.take_wanted();
        assert!(!c.set_size(N, None, Size::new(40, 20)), "same size");
        c.forget(N, false);
        c.size(N, None);
        assert!(c.set_size(N, None, Size::new(60, 20)), "new size");
    }

    #[test]
    fn a_destroyed_node_leaves_nothing() {
        let mut c = MeasureCache::new();
        c.size(N, None);
        c.insets(N, [0.0, 0.0]);
        c.forget(N, true);
        assert!(c.is_complete());
        c.set_size(N, None, Size::new(1, 1));
        c.forget(N, true);
        assert_eq!(c.size(N, None), Size::ZERO);
    }

    #[test]
    fn insets_are_measured_again_for_another_safe_area() {
        let mut c = MeasureCache::new();
        let i = EdgeInsets::only(0, 56, 0, 0);
        assert_eq!(c.insets(N, [24.0, 0.0]), EdgeInsets::ZERO);
        c.take_wanted();
        assert!(c.set_insets(N, [24.0, 0.0], i));
        assert_eq!(c.insets(N, [24.0, 0.0]), i);
        // Rotated: the old insets stand in.
        assert_eq!(c.insets(N, [0.0, 0.0]), i);
        assert_eq!(c.take_wanted(), (vec![], vec![N]));
        assert!(!c.set_insets(N, [0.0, 0.0], i));
    }
}
