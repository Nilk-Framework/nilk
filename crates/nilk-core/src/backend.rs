//! The mutation-based interface every renderer implements.

use std::fmt;

use crate::layout::{Rect, Size};
use crate::style::StyleProp;
use crate::text::TextLayout;

/// Identifies a node. Allocated by the core (never reused within a
/// `VirtualDom`), so backends only map it to their own handles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u64);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// The kinds of native view. Layout-only widgets (`Row`, `Column`,
/// `Padding`, ...) have no native view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NodeKind {
    /// A plain container whose children are placed with
    /// [`Backend::set_frame`].
    View,
    /// A text label. Content is set with [`Backend::set_text`] (plain
    /// text) or [`Backend::set_text_layout`] (styled).
    Text,
    /// A push button. Props: `label` (Str), `enabled` (Bool).
    Button,
    /// An image. Props: `src` (Str: `asset:<path>` or an `http(s)` URL),
    /// `fit` (Int, a [`BoxFit`](crate::BoxFit) as `BoxFit as i64`). Reports
    /// [`EventKind::ImageLoad`] once loaded or failed.
    Image,
    /// An editable text field. Props: `value` (Str), `hint` (Str),
    /// `obscure` (Bool), `keyboard` (Int, a
    /// [`TextInputType`](crate::TextInputType)), `action` (Int, a
    /// [`TextInputAction`](crate::TextInputAction)), `max_lines` (Int),
    /// `enabled` (Bool). Reports `TextChanged` and `TextSubmitted`.
    TextField,
    /// A scrolling container. Props: `axis` (Int: 0 horizontal, 1
    /// vertical). Its children are placed in its content (in content
    /// coordinates), sized with [`Backend::set_content_size`]; reports
    /// [`EventKind::Scroll`].
    ScrollView,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropValue {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    /// The prop was removed: restore the native default.
    Unset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum EventKind {
    Press,
    Tap,
    DoubleTap,
    LongPress,
    PanStart,
    PanUpdate,
    PanEnd,
    TextChanged,
    TextSubmitted,
    Scroll,
    /// Loaded or failed.
    ImageLoad,
    /// Reported by the core (never the backend) after layout.
    Layout,
}

/// Renderer interface. All methods are called on the UI thread, in the
/// order the changes must be applied.
pub trait Backend {
    /// Creates a detached native node.
    fn create_node(&mut self, id: NodeId, kind: NodeKind);
    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue);
    /// Sets one visual property (background, border, ...).
    fn set_style_prop(&mut self, node: NodeId, prop: &StyleProp);
    /// Sets unstyled text with default paragraph options, replacing any
    /// styling from [`set_text_layout`](Self::set_text_layout).
    fn set_text(&mut self, node: NodeId, text: &str);
    /// Sets styled text: everything about `node`'s text is replaced. The
    /// default implementation drops the styling.
    fn set_text_layout(&mut self, node: NodeId, layout: &TextLayout) {
        self.set_text(node, &layout.text());
    }
    /// Inserts `child` into `parent` so that it ends up at `index`. If
    /// `child` is already a child of `parent` this is a move: `index` is its
    /// position after it has been taken out. The order is the z-order;
    /// positions come from [`set_frame`](Self::set_frame).
    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize);
    /// Detaches `child` from `parent` (it is destroyed separately).
    fn remove_child(&mut self, parent: NodeId, child: NodeId);
    /// Positions `node` within its parent, in logical pixels.
    fn set_frame(&mut self, node: NodeId, frame: Rect);
    /// Several frames at once, after a layout pass. Backends with a costly
    /// per-call overhead (JNI) override this to batch.
    fn set_frames(&mut self, frames: &[(NodeId, Rect)]) {
        for &(node, frame) in frames {
            self.set_frame(node, frame);
        }
    }
    /// Size of `text` laid out at most `max_width` wide (`None`: one line
    /// per paragraph), honoring its `max_lines`. The width is that of the
    /// widest line; the core applies [`TextWidthBasis`](crate::TextWidthBasis)
    /// and `soft_wrap`. Called during layout; results are cached by the core.
    fn measure_text(&mut self, text: &TextLayout, max_width: Option<f32>) -> Size;
    /// Natural size of a native control (e.g. a button with its label),
    /// at most `max_width` wide.
    fn measure_node(&mut self, node: NodeId, max_width: Option<f32>) -> Size;
    /// Starts or stops reporting `event` on `node`. Reported events go to
    /// `VirtualDom::handle_event`.
    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool);
    /// Releases a native node. Its children have already been destroyed.
    fn destroy_node(&mut self, node: NodeId);
    /// Sets the size of a scroll view's content (in logical pixels), after
    /// a layout pass that changed it.
    fn set_content_size(&mut self, node: NodeId, size: Size) {
        let _ = (node, size);
    }
    /// Scrolls a scroll view to `offset` along its axis (clamped by the
    /// platform), reporting the new position with a `Scroll` event.
    fn scroll_to(&mut self, node: NodeId, offset: f32, animated: bool) {
        let _ = (node, offset, animated);
    }
    /// Attaches the root container to the screen. Its frame is the window
    /// and is not sent with `set_frame`.
    fn mount_root(&mut self, node: NodeId);
    /// Asks the platform to call `VirtualDom::flush` soon, from its main
    /// loop. Called at most once per batch of updates.
    fn request_flush(&mut self);
    /// A function that asks the platform, from any thread, to call
    /// `VirtualDom::flush` soon. Async tasks use it to deliver their
    /// results (without it, results wait for the next flush), and hot
    /// reload (feature `hot-reload` of `nilk`) only runs where this
    /// returns `Some`.
    fn waker(&self) -> Option<std::sync::Arc<dyn Fn() + Send + Sync>> {
        None
    }
    /// The same as [`waker`](Backend::waker), its former name.
    fn hot_waker(&self) -> Option<std::sync::Arc<dyn Fn() + Send + Sync>> {
        self.waker()
    }
}
