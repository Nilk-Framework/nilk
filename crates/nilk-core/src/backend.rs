//! The mutation-based interface every renderer implements.

use std::fmt;

use crate::layout::{EdgeInsets, Rect, Size};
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
    /// `enabled` (Bool), `hint_color` (Int, ARGB), `collapsed` (Bool: no
    /// border, underline or padding), and the text's style: `font_family`
    /// (Str), `font_size` (Float), `font_weight` (Int, 100-900), `italic`
    /// (Bool), `color` (Int, ARGB), `letter_spacing` (Float). Reports
    /// `TextChanged` and `TextSubmitted`.
    TextField,
    /// A scrolling container. Props: `axis` (Int: 0 horizontal, 1
    /// vertical). Its children are placed in its content (in content
    /// coordinates), sized with [`Backend::set_content_size`]; reports
    /// [`EventKind::Scroll`].
    ScrollView,
    /// A stack of screens: its children are [`Screen`](NodeKind::Screen)s.
    /// [`Backend::set_stack`] says which are on the stack and which is
    /// shown. Reports [`EventKind::NavigatorPop`] when the user pops
    /// natively (iOS's back button and swipe).
    Navigator,
    /// One screen of a [`Navigator`](NodeKind::Navigator) or
    /// [`Tabs`](NodeKind::Tabs). The core lays out its content inside the
    /// insets [`Backend::screen_insets`] reports (a header, a tab bar).
    /// Props: `title` (Str), `header` (Bool: show a header bar with the
    /// title and a back button), `modal` (Bool: presented from the bottom),
    /// `tab_title` (Str: its label in a tab bar), `tab_icon` and
    /// `tab_selected_icon` (Str: asset paths of its icon in a tab bar, to
    /// tint; without `tab_selected_icon`, `tab_icon` is used when selected).
    Screen,
    /// Screens with a tab bar, one shown at a time. Its children are
    /// [`Screen`](NodeKind::Screen)s, one per tab. Props: `selected` (Int,
    /// the index of the shown tab; it is set before the screens are
    /// inserted, so keep it until that tab exists). Reports
    /// [`EventKind::TabSelect`] when the user picks a tab.
    Tabs,
    /// A date and time picker. Props: `mode` (Int, a
    /// [`DatePickerMode`](crate::DatePickerMode)), `display` (Int, a
    /// [`DatePickerDisplay`](crate::DatePickerDisplay)), `date`, `min` and
    /// `max` (Int, `yyyymmdd`), `time` (Int, minutes since midnight),
    /// `hour24` (Bool), `minute_interval` (Int), `enabled` (Bool). Reports
    /// `DateChange` and `TimeChange`.
    DatePicker,
}

/// How a navigator's stack changed, for [`Backend::set_stack`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Transition {
    /// No animation: the first stack, or a change made natively.
    None,
    /// A new screen came on top: slide it in (up, if it is `modal`).
    Push,
    /// The top screen left: slide it out, uncovering the one below.
    Pop,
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
    /// A navigator's user popped screens natively (iOS's back button or
    /// swipe): [`Event::NavigatorPopped`](crate::Event::NavigatorPopped).
    NavigatorPop,
    /// The user picked a tab: [`Event::TabSelected`](crate::Event::TabSelected).
    TabSelect,
    /// The user picked a day: [`Event::DateChanged`](crate::Event::DateChanged).
    DateChange,
    /// The user picked a time: [`Event::TimeChanged`](crate::Event::TimeChanged).
    TimeChange,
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
    /// [`measure_text`](Backend::measure_text) for each of `texts`, in
    /// order. The core asks for the texts of a layout pass at once; a
    /// backend whose measurements cross to the platform overrides this to
    /// cross once.
    fn measure_texts(&mut self, texts: &[(&TextLayout, Option<f32>)]) -> Vec<Size> {
        texts
            .iter()
            .map(|(t, w)| self.measure_text(t, *w))
            .collect()
    }
    /// Natural size of a native control (e.g. a button with its label),
    /// at most `max_width` wide.
    fn measure_node(&mut self, node: NodeId, max_width: Option<f32>) -> Size;
    /// What [`measure_node`](Backend::measure_node) or
    /// [`screen_insets`](Backend::screen_insets) reported for `node` may no
    /// longer hold: its props or text changed, the window changed, or it
    /// was `destroyed`. A backend that answers from a cache (because the
    /// platform measures on another thread, see
    /// [`MeasureCache`](crate::measure_cache::MeasureCache)) drops its
    /// entries for `node`.
    fn forget_measure(&mut self, node: NodeId, destroyed: bool) {
        let _ = (node, destroyed);
    }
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
    /// Sets the stack of navigator `navigator`: `screens`, its children,
    /// bottom first; the last one is shown. Called after the screens are
    /// inserted, whenever the stack changes. A backend without native
    /// navigation can rely on the default, which hides every screen but
    /// the top one with the `hidden` prop.
    fn set_stack(&mut self, navigator: NodeId, screens: &[NodeId], transition: Transition) {
        let _ = (navigator, transition);
        let top = screens.len().saturating_sub(1);
        for (i, &s) in screens.iter().enumerate() {
            self.set_prop(s, "hidden", &PropValue::Bool(i != top));
        }
    }
    /// The space at the edges of `screen` (a child of a navigator or tabs)
    /// that native bars cover: a header, a tab bar. The core lays out the
    /// screen's content inside it, and screens' `SafeArea`s take it into
    /// account. Asked after the screen is inserted and when its props or
    /// the window change.
    fn screen_insets(&mut self, screen: NodeId) -> EdgeInsets {
        let _ = screen;
        EdgeInsets::ZERO
    }
    /// The navigator that back (Android) would pop, if nothing else handles
    /// it first: a platform can animate the pop while the user drags
    /// (predictive back). `None`: back does something else (a screen's own
    /// back handler, or leaving the app). Sent when it changes.
    fn set_back_target(&mut self, navigator: Option<NodeId>) {
        let _ = navigator;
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
    /// Applies a buffer of commands from a
    /// [`CommandBuffer`](crate::commands::CommandBuffer): every change of a
    /// flush, in order. The default decodes the buffer and calls this
    /// backend's own methods; a platform overrides it to apply the whole
    /// buffer with one call across its bridge.
    fn apply_commands(&mut self, commands: &[u8]) {
        crate::commands::replay(commands, self);
    }

    /// Snapshot of the native node tree as debug data (debug builds with the
    /// `hot-reload` feature only). Called after each flush to update the
    /// debug channel. The default returns an empty list.
    #[cfg(feature = "hot-reload")]
    fn debug_tree(&self) -> Vec<nilk_hot::DebugNode> {
        Vec::new()
    }

    /// The same as [`waker`](Backend::waker), its former name.
    fn hot_waker(&self) -> Option<std::sync::Arc<dyn Fn() + Send + Sync>> {
        self.waker()
    }
}
