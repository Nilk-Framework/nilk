//! Test support: a [`MockBackend`] that records every operation and checks
//! it against a model of the native tree, and a [`TestApp`] harness.

mod mock;

pub use mock::{Held, HeldCall, MockPlatform};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use nilk_core::commands::CommandBuffer;
use nilk_core::measure_cache::MeasureCache;
use nilk_core::{
    Backend, DragEvent, EdgeInsets, Event, EventKind, NodeId, NodeKind, Offset, PressEvent,
    PropValue, Rect, ScrollEvent, Size, StyleProp, TapEvent, TextLayout, Transition, VirtualDom,
    Widget, WindowMetrics, component_fn,
};

/// Width of one character in the fake text measurer.
pub const CHAR_WIDTH: f32 = 8.0;
/// Height of one line in the fake text measurer.
pub const LINE_HEIGHT: f32 = 20.0;
/// Height of a text field in the mock (one line).
pub const FIELD_HEIGHT: f32 = 48.0;
/// The mock size of a compact date `DatePicker` (a time one is half as
/// wide, a date-and-time one twice).
pub const DATE_PICKER_COMPACT: Size = Size {
    width: 120.0,
    height: 36.0,
};
/// The mock size of an inline `DatePicker`.
pub const DATE_PICKER_INLINE: Size = Size {
    width: 320.0,
    height: 330.0,
};
/// The mock size of a wheels `DatePicker`.
pub const DATE_PICKER_WHEELS: Size = Size {
    width: 320.0,
    height: 216.0,
};
/// The height of a header or a tab bar on the mock backend.
pub const BAR_HEIGHT: f32 = 56.0;
/// The window `TestApp` lays out into.
pub const WINDOW: Size = Size {
    width: 360.0,
    height: 640.0,
};

/// Fake text measurement: at the default 16px font every character is
/// [`CHAR_WIDTH`] wide and lines are [`LINE_HEIGHT`] high; both scale with
/// the font size. Letter spacing adds to every character, `height` sets the
/// line height to that multiple of the font size, and the line height is
/// that of the paragraph's style (runs don't change it). Words wrap greedily
/// at `max_width` and `max_lines` truncates.
pub fn measure_layout(layout: &TextLayout, max_width: Option<f32>) -> Size {
    measure_layout_at(layout, max_width, 1.0)
}

/// [`measure_layout`] with the system text size at `scale`
/// ([`use_text_scale`](nilk_core::use_text_scale)): font sizes are
/// multiplied by it, capped by each style's
/// [`max_font_scale`](nilk_core::TextStyle::max_font_scale), as platforms
/// draw them.
pub fn measure_layout_at(layout: &TextLayout, max_width: Option<f32>, scale: f32) -> Size {
    // Each character with its advance.
    let chars: Vec<(char, f32)> = layout
        .runs
        .iter()
        .flat_map(|run| {
            let style = layout.run_style(run);
            let advance = CHAR_WIDTH * style.font_size.unwrap_or(16.0) * style.font_scale(scale)
                / 16.0
                + style.letter_spacing.unwrap_or(0.0);
            run.text.chars().map(move |c| (c, advance))
        })
        .collect();
    let size = layout.style.font_size.unwrap_or(16.0) * layout.style.font_scale(scale);
    let line_height = match layout.style.height {
        Some(h) => size * h,
        None => LINE_HEIGHT * size / 16.0,
    };
    let mut lines = Vec::new(); // widths
    for paragraph in chars.split(|&(c, _)| c == '\n') {
        let mut line = 0.0f32;
        let mut first = true;
        for word in paragraph.split(|&(c, _)| c == ' ') {
            let space = paragraph
                .iter()
                .find(|(c, _)| *c == ' ')
                .map_or(CHAR_WIDTH, |&(_, a)| a);
            let len: f32 = word.iter().map(|&(_, a)| a).sum();
            let needed = if first { len } else { line + space + len };
            match max_width {
                Some(max) if !first && needed > max + 0.001 => {
                    lines.push(line);
                    line = len;
                }
                _ => line = needed,
            }
            first = false;
        }
        lines.push(line);
    }
    if let Some(max) = layout.max_lines {
        lines.truncate(max.max(1) as usize);
    }
    let widest = lines.iter().copied().fold(0.0, f32::max);
    Size::new(widest, lines.len() as f32 * line_height)
}

/// The text scale the app was given, as a platform reads the system
/// setting.
fn system_text_scale() -> f32 {
    nilk_core::untrack(nilk_core::use_text_scale)
}

/// [`measure_layout`] for unstyled text.
pub fn measure_text(text: &str, max_width: Option<f32>) -> Size {
    measure_layout(&TextLayout::new(text), max_width)
}

/// One recorded backend call.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Create(NodeId, NodeKind),
    SetProp(NodeId, String, PropValue),
    Style(NodeId, StyleProp),
    Frame(NodeId, Rect),
    SetText(NodeId, String),
    SetTextLayout(NodeId, TextLayout),
    Insert {
        parent: NodeId,
        child: NodeId,
        index: usize,
    },
    Remove {
        parent: NodeId,
        child: NodeId,
    },
    Listen(NodeId, EventKind, bool),
    Destroy(NodeId),
    MountRoot(NodeId),
    RequestFlush,
    ContentSize(NodeId, Size),
    ScrollTo(NodeId, f32, bool),
    /// A navigator's stack: its screens, bottom first, and the transition.
    Stack(NodeId, Vec<NodeId>, Transition),
}

/// Compact form used in test assertions, e.g. `insert #2 <- #3 @0`.
impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Op::Create(id, kind) => write!(f, "create {id} {kind:?}"),
            Op::SetProp(id, name, value) => {
                write!(f, "set_prop {id} {name}=")?;
                match value {
                    PropValue::Str(s) => write!(f, "{s:?}"),
                    PropValue::Int(v) => write!(f, "{v}"),
                    PropValue::Float(v) => write!(f, "{v}"),
                    PropValue::Bool(v) => write!(f, "{v}"),
                    PropValue::Unset => write!(f, "unset"),
                }
            }
            Op::Style(id, prop) => write!(f, "style {id} {prop}"),
            Op::Frame(id, rect) => write!(f, "frame {id} {rect}"),
            Op::SetText(id, text) => write!(f, "set_text {id} {text:?}"),
            Op::SetTextLayout(id, layout) => write!(f, "set_text_layout {id} {layout}"),
            Op::Insert {
                parent,
                child,
                index,
            } => write!(f, "insert {parent} <- {child} @{index}"),
            Op::Remove { parent, child } => write!(f, "remove {parent} -/- {child}"),
            Op::Listen(id, event, on) => {
                write!(
                    f,
                    "listen {id} {event:?} {}",
                    if *on { "on" } else { "off" }
                )
            }
            Op::Destroy(id) => write!(f, "destroy {id}"),
            Op::MountRoot(id) => write!(f, "mount_root {id}"),
            Op::RequestFlush => write!(f, "request_flush"),
            Op::ContentSize(id, size) => {
                write!(f, "content_size {id} {}x{}", size.width, size.height)
            }
            Op::Stack(id, screens, transition) => {
                let list: Vec<String> = screens.iter().map(|s| s.to_string()).collect();
                write!(f, "stack {id} [{}] {transition:?}", list.join(", "))
            }
            Op::ScrollTo(id, offset, animated) => write!(
                f,
                "scroll_to {id} {offset}{}",
                if *animated { " animated" } else { "" }
            ),
        }
    }
}

#[derive(Debug)]
struct MockNode {
    kind: NodeKind,
    text: String,
    props: BTreeMap<String, PropValue>,
    styles: Vec<StyleProp>,
    frame: Option<Rect>,
    children: Vec<NodeId>,
    parent: Option<NodeId>,
    events: BTreeSet<EventKind>,
    content: Size,
    /// Scroll position along the scroll axis.
    offset: f32,
}

impl MockNode {
    fn hidden(&self) -> bool {
        self.props.get("hidden") == Some(&PropValue::Bool(true))
    }
}

/// An animated scroll in progress: moves from `from` to `to` over `frames`
/// flushes, reporting the offset on each (see [`TestApp::animate_scrolls`]).
#[derive(Clone, Copy)]
struct ScrollAnimation {
    node: NodeId,
    from: f32,
    to: f32,
    frames: u32,
    done: u32,
}

/// Records operations and maintains the native tree they describe.
/// Invalid sequences (unknown nodes, double insert, destroying a node that
/// still has children...) panic immediately.
#[derive(Default)]
pub struct MockBackend {
    /// How many times text was measured (the core caches measurements).
    pub text_measures: usize,
    ops: Vec<Op>,
    nodes: HashMap<NodeId, MockNode>,
    root: Option<NodeId>,
    /// Scrolls done by `scroll_to`, to report like a platform would.
    scrolled: Vec<NodeId>,
    /// Frames each animated scroll takes; `None` jumps at once (default).
    animate_frames: Option<u32>,
    /// The animated scroll in progress, if any.
    animation: Option<ScrollAnimation>,
    /// The navigator back would pop, as the core last said.
    pub back_target: Option<NodeId>,
    /// Each navigator's stack, as last set.
    stacks: HashMap<NodeId, Vec<NodeId>>,
    /// Inside `apply_commands`: the buffer counted as one native call.
    replaying: bool,
    /// Answers `measure_node` and `screen_insets` from what it measured
    /// before, as a platform measuring on its main thread does for a core
    /// on another thread; [`TestApp`] delivers the measurements it lacked
    /// ([`answer_measurements`](Self::answer_measurements)).
    deferred: Option<MeasureCache>,
}

impl MockBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the operations recorded since the last call.
    pub fn take_ops(&mut self) -> Vec<Op> {
        std::mem::take(&mut self.ops)
    }

    fn node(&mut self, id: NodeId) -> &mut MockNode {
        self.nodes
            .get_mut(&id)
            .unwrap_or_else(|| panic!("op on unknown or destroyed node {id}"))
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn text(&self, id: NodeId) -> &str {
        &self.nodes[&id].text
    }

    pub fn prop(&self, id: NodeId, name: &str) -> Option<&PropValue> {
        self.nodes[&id].props.get(name)
    }

    /// The last frame set on `id`.
    pub fn frame(&self, id: NodeId) -> Rect {
        self.nodes[&id]
            .frame
            .unwrap_or_else(|| panic!("{id} has no frame"))
    }

    /// The content size last set on scroll view `id`.
    pub fn content_size(&self, id: NodeId) -> Size {
        self.nodes[&id].content
    }

    /// The scroll position of scroll view `id`.
    pub fn scroll_offset(&self, id: NodeId) -> f32 {
        self.nodes[&id].offset
    }

    /// The largest scroll offset of scroll view `id`: content minus frame.
    pub fn max_scroll(&self, id: NodeId) -> f32 {
        let n = &self.nodes[&id];
        let frame = n.frame.unwrap_or_default();
        let vertical = n.props.get("axis") != Some(&PropValue::Int(0));
        let (content, view) = if vertical {
            (n.content.height, frame.height)
        } else {
            (n.content.width, frame.width)
        };
        (content - view).max(0.0)
    }

    /// Advances an animated scroll by one frame and queues its `Scroll`
    /// report. Drops the animation if its node is gone.
    fn advance_scroll_animation(&mut self) -> Option<NodeId> {
        let a = self.animation?;
        if !self.nodes.contains_key(&a.node) {
            self.animation = None;
            return None;
        }
        let done = a.done + 1;
        let t = done as f32 / a.frames as f32;
        let offset = a.from + (a.to - a.from) * t;
        if done >= a.frames {
            self.animation = None;
        } else if let Some(anim) = self.animation.as_mut() {
            anim.done = done;
        }
        let max = self.max_scroll(a.node);
        self.node(a.node).offset = offset.clamp(0.0, max);
        self.scrolled.push(a.node);
        Some(a.node)
    }

    /// Whether an animated scroll is still moving.
    fn animating(&self) -> bool {
        self.animation.is_some()
    }

    /// Stops the animated scroll on `node`, as a user's drag does.
    fn cancel_scroll_animation(&mut self, node: NodeId) {
        if self.animation.is_some_and(|a| a.node == node) {
            self.animation = None;
        }
    }

    /// The native parent of `id`.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[&id].parent
    }

    /// The native children of `id`, in order.
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[&id].children
    }

    /// Whether `id` listens to `event`.
    pub fn listens(&self, id: NodeId, event: EventKind) -> bool {
        self.nodes[&id].events.contains(&event)
    }

    /// All nodes of `kind`, depth-first from the root.
    pub fn all(&self, kind: NodeKind) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack: Vec<NodeId> = self.root.into_iter().collect();
        while let Some(id) = stack.pop() {
            let n = &self.nodes[&id];
            if n.hidden() {
                continue;
            }
            if n.kind == kind {
                out.push(id);
            }
            stack.extend(n.children.iter().rev());
        }
        out
    }

    pub fn styles(&self, id: NodeId) -> &[StyleProp] {
        &self.nodes[&id].styles
    }

    /// The first node (depth-first from the root) whose last value for
    /// `style`'s variant equals `style`.
    pub fn find_styled(&self, style: &StyleProp) -> Option<NodeId> {
        let mut stack: Vec<NodeId> = self.root.into_iter().collect();
        while let Some(id) = stack.pop() {
            let n = &self.nodes[&id];
            if n.styles.contains(style) {
                return Some(id);
            }
            stack.extend(n.children.iter().rev());
        }
        None
    }

    /// Depth-first search from the root for a node. Hidden views (and
    /// what's in them) are skipped, as a user can't see or touch them.
    pub fn find(
        &self,
        pred: impl Fn(NodeKind, &str, &BTreeMap<String, PropValue>) -> bool,
    ) -> Option<NodeId> {
        let mut stack: Vec<NodeId> = self.root.into_iter().collect();
        while let Some(id) = stack.pop() {
            let n = &self.nodes[&id];
            if n.hidden() {
                continue;
            }
            if pred(n.kind, &n.text, &n.props) {
                return Some(id);
            }
            stack.extend(n.children.iter().rev());
        }
        None
    }

    /// The mounted tree as indented text with frames, e.g.
    /// `View\n  Text "a" [0,0 8x20]`. A hidden view shows as `View hidden`,
    /// without what's in it.
    pub fn tree(&self) -> String {
        self.render_tree(true)
    }

    /// Like [`tree`](Self::tree) without frames.
    pub fn shape(&self) -> String {
        self.render_tree(false)
    }

    fn render_tree(&self, frames: bool) -> String {
        fn walk(b: &MockBackend, id: NodeId, depth: usize, frames: bool, out: &mut String) {
            let n = &b.nodes[&id];
            out.push_str(&"  ".repeat(depth));
            match n.kind {
                NodeKind::Text => out.push_str(&format!("Text {:?}", n.text)),
                NodeKind::Button => match n.props.get("label") {
                    Some(PropValue::Str(l)) => out.push_str(&format!("Button {l:?}")),
                    _ => out.push_str("Button"),
                },
                NodeKind::TextField => match n.props.get("value") {
                    Some(PropValue::Str(v)) => out.push_str(&format!("TextField {v:?}")),
                    _ => out.push_str("TextField"),
                },
                NodeKind::Image => match n.props.get("src") {
                    Some(PropValue::Str(v)) => out.push_str(&format!("Image {v:?}")),
                    _ => out.push_str("Image"),
                },
                NodeKind::DatePicker => {
                    out.push_str("DatePicker");
                    if let Some(v) = picker_value(&n.props) {
                        out.push(' ');
                        out.push_str(&v);
                    }
                }
                NodeKind::Screen => {
                    out.push_str("Screen");
                    for key in ["title", "tab_title"] {
                        if let Some(PropValue::Str(t)) = n.props.get(key) {
                            out.push_str(&format!(" {t:?}"));
                        }
                    }
                    for key in ["tab_icon", "tab_selected_icon"] {
                        if let Some(PropValue::Str(t)) = n.props.get(key) {
                            out.push_str(&format!(" {key}={t:?}"));
                        }
                    }
                    for key in ["header", "modal"] {
                        if n.props.get(key) == Some(&PropValue::Bool(true)) {
                            out.push_str(&format!(" {key}"));
                        }
                    }
                }
                kind => out.push_str(&format!("{kind:?}")),
            }
            if let Some(frame) = n.frame.filter(|_| frames) {
                out.push_str(&format!(" [{frame}]"));
            }
            if n.hidden() {
                out.push_str(" hidden\n");
                return;
            }
            out.push('\n');
            for &c in &n.children {
                walk(b, c, depth + 1, frames, out);
            }
        }
        let mut out = String::new();
        if let Some(root) = self.root {
            walk(self, root, 0, frames, &mut out);
        }
        out
    }
}

impl MockBackend {
    /// Records an op and counts it as one native call (`nilk_core::stats`).
    fn record(&mut self, op: Op) {
        if !self.replaying {
            nilk_core::stats::native_call(op_bytes(&op));
        }
        self.ops.push(op);
    }
}

/// An op's payload for `nilk_core::stats`: 8 bytes per id or number, strings
/// as UTF-8.
fn op_bytes(op: &Op) -> usize {
    match op {
        Op::Create(..) | Op::Destroy(_) | Op::MountRoot(_) => 16,
        Op::SetProp(_, name, value) => {
            16 + name.len()
                + match value {
                    PropValue::Str(s) => s.len(),
                    _ => 8,
                }
        }
        Op::Style(..) => 24,
        Op::Frame(..) => 24,
        Op::SetText(_, text) => 8 + text.len(),
        Op::SetTextLayout(_, layout) => 8 + layout.text().len(),
        Op::Insert { .. } => 24,
        Op::Remove { .. } => 16,
        Op::Listen(..) => 24,
        Op::RequestFlush => 0,
        Op::ContentSize(..) => 16,
        Op::ScrollTo(..) => 16,
        Op::Stack(_, screens, _) => 16 + 8 * screens.len(),
    }
}

impl MockBackend {
    /// Buttons: label width plus 16 on each side, 40 high. Text fields:
    /// 200 wide (at most `max_width`), [`FIELD_HEIGHT`] high per line.
    fn measure_node_now(&mut self, node: NodeId, max_width: Option<f32>) -> Size {
        nilk_core::stats::native_call(16);
        let n = self.node(node);
        match (n.kind, n.props.get("label")) {
            (NodeKind::Button, Some(PropValue::Str(label))) => {
                let scale = system_text_scale();
                Size::new(
                    label.chars().count() as f32 * CHAR_WIDTH * scale + 32.0,
                    40.0f32.max(LINE_HEIGHT * scale + 16.0),
                )
            }
            (NodeKind::Button, _) => Size::new(32, 40),
            (NodeKind::TextField, _) => {
                let lines = match n.props.get("max_lines") {
                    Some(PropValue::Int(l)) => *l as f32,
                    _ => 1.0,
                };
                Size::new(max_width.unwrap_or(200.0).min(200.0), FIELD_HEIGHT * lines)
            }
            (NodeKind::DatePicker, _) => {
                let int = |name| match n.props.get(name) {
                    Some(PropValue::Int(i)) => *i,
                    _ => 0,
                };
                match (int("display"), int("mode")) {
                    // Compact: a field as wide as its value.
                    (0, 1) => {
                        Size::new(DATE_PICKER_COMPACT.width / 2.0, DATE_PICKER_COMPACT.height)
                    }
                    (0, 2) => {
                        Size::new(DATE_PICKER_COMPACT.width * 2.0, DATE_PICKER_COMPACT.height)
                    }
                    (0, _) => DATE_PICKER_COMPACT,
                    (1, _) => DATE_PICKER_INLINE,
                    _ => DATE_PICKER_WHEELS,
                }
            }
            (kind, _) => panic!("measure_node on {kind:?} {node}"),
        }
    }

    /// A header is [`BAR_HEIGHT`] at the top; a tab bar [`BAR_HEIGHT`] at
    /// the bottom of each tab.
    fn screen_insets_now(&mut self, screen: NodeId) -> EdgeInsets {
        let n = self.node(screen);
        let header = n.props.get("header") == Some(&PropValue::Bool(true));
        let parent = n.parent;
        let in_tabs = parent.is_some_and(|p| self.nodes[&p].kind == NodeKind::Tabs);
        EdgeInsets::only(
            0,
            if header { BAR_HEIGHT } else { 0.0 },
            0,
            if in_tabs { BAR_HEIGHT } else { 0.0 },
        )
    }

    /// Answers `measure_node` and `screen_insets` only from earlier
    /// measurements, like a backend whose platform measures on another
    /// thread.
    pub fn defer_measurements(&mut self) {
        self.deferred = Some(MeasureCache::new());
    }

    /// Measures what deferred `measure_node` and `screen_insets` calls
    /// lacked, as the platform would on its own thread: the controls with
    /// a new size, and whether any screen's insets changed.
    pub fn answer_measurements(&mut self) -> (Vec<NodeId>, bool) {
        let Some(mut cache) = self.deferred.take() else {
            return (Vec::new(), false);
        };
        let (sizes, screens) = cache.take_wanted();
        let mut nodes = Vec::new();
        for (node, width) in sizes {
            if self.nodes.contains_key(&node) {
                let size = self.measure_node_now(node, width);
                if cache.set_size(node, width, size) && !nodes.contains(&node) {
                    nodes.push(node);
                }
            }
        }
        let mut insets = false;
        for screen in screens {
            if self.nodes.contains_key(&screen) {
                let i = self.screen_insets_now(screen);
                insets |= cache.set_insets(screen, [0.0, 0.0], i);
            }
        }
        self.deferred = Some(cache);
        (nodes, insets)
    }
}

impl Backend for MockBackend {
    /// One native call for the whole buffer, as on Android; then each
    /// command is recorded as an op, as if called directly.
    fn apply_commands(&mut self, commands: &[u8]) {
        nilk_core::stats::native_call(commands.len());
        self.replaying = true;
        nilk_core::commands::replay(commands, self);
        self.replaying = false;
    }

    fn create_node(&mut self, id: NodeId, kind: NodeKind) {
        self.record(Op::Create(id, kind));
        let old = self.nodes.insert(
            id,
            MockNode {
                kind,
                text: String::new(),
                props: BTreeMap::new(),
                styles: Vec::new(),
                frame: None,
                children: Vec::new(),
                parent: None,
                events: BTreeSet::new(),
                content: Size::ZERO,
                offset: 0.0,
            },
        );
        assert!(old.is_none(), "node {id} created twice");
    }

    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
        self.record(Op::SetProp(node, name.to_owned(), value.clone()));
        let n = self.node(node);
        if *value == PropValue::Unset {
            n.props.remove(name);
        } else {
            n.props.insert(name.to_owned(), value.clone());
        }
    }

    fn set_style_prop(&mut self, node: NodeId, prop: &StyleProp) {
        self.record(Op::Style(node, prop.clone()));
        let styles = &mut self.node(node).styles;
        styles.retain(|p| std::mem::discriminant(p) != std::mem::discriminant(prop));
        styles.push(prop.clone());
    }

    fn set_frame(&mut self, node: NodeId, frame: Rect) {
        self.record(Op::Frame(node, frame));
        self.node(node).frame = Some(frame);
    }

    /// One native call for the whole pass, as on Android.
    fn set_frames(&mut self, frames: &[(NodeId, Rect)]) {
        if !self.replaying {
            nilk_core::stats::native_call(frames.len() * 24);
        }
        for &(node, frame) in frames {
            self.ops.push(Op::Frame(node, frame));
            self.node(node).frame = Some(frame);
        }
    }

    fn measure_text(&mut self, text: &TextLayout, max_width: Option<f32>) -> Size {
        nilk_core::stats::native_call(text.text().len() + 8);
        self.text_measures += 1;
        measure_layout_at(text, max_width, system_text_scale())
    }

    /// One native call for the whole batch, as a platform backend makes.
    fn measure_texts(&mut self, texts: &[(&TextLayout, Option<f32>)]) -> Vec<Size> {
        let bytes: usize = texts.iter().map(|(t, _)| t.text().len() + 8).sum();
        nilk_core::stats::native_call(bytes);
        self.text_measures += texts.len();
        let scale = system_text_scale();
        texts
            .iter()
            .map(|(t, w)| measure_layout_at(t, *w, scale))
            .collect()
    }

    fn measure_node(&mut self, node: NodeId, max_width: Option<f32>) -> Size {
        match &mut self.deferred {
            Some(cache) => cache.size(node, max_width),
            None => self.measure_node_now(node, max_width),
        }
    }

    fn forget_measure(&mut self, node: NodeId, destroyed: bool) {
        if let Some(cache) = &mut self.deferred {
            cache.forget(node, destroyed);
        }
    }

    fn set_text(&mut self, node: NodeId, text: &str) {
        self.record(Op::SetText(node, text.to_owned()));
        self.node(node).text = text.to_owned();
    }

    fn set_text_layout(&mut self, node: NodeId, layout: &TextLayout) {
        self.record(Op::SetTextLayout(node, layout.clone()));
        self.node(node).text = layout.text();
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        self.record(Op::Insert {
            parent,
            child,
            index,
        });
        match self.node(child).parent {
            Some(p) if p == parent => self.node(parent).children.retain(|&c| c != child),
            Some(p) => panic!("insert {child} into {parent}: already a child of {p}"),
            None => {}
        }
        let list = &mut self.node(parent).children;
        assert!(
            index <= list.len(),
            "insert {child} into {parent} at {index}: out of bounds"
        );
        list.insert(index, child);
        self.node(child).parent = Some(parent);
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        self.record(Op::Remove { parent, child });
        assert_eq!(
            self.node(child).parent,
            Some(parent),
            "remove {child}: not a child of {parent}"
        );
        self.node(parent).children.retain(|&c| c != child);
        self.node(child).parent = None;
    }

    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
        self.record(Op::Listen(node, event, enabled));
        let events = &mut self.node(node).events;
        if enabled {
            assert!(events.insert(event), "{node} already listens to {event:?}");
        } else {
            assert!(
                events.remove(&event),
                "{node} was not listening to {event:?}"
            );
        }
    }

    fn destroy_node(&mut self, node: NodeId) {
        self.record(Op::Destroy(node));
        let n = self
            .nodes
            .remove(&node)
            .unwrap_or_else(|| panic!("destroy unknown node {node}"));
        assert!(
            n.children.is_empty(),
            "destroy {node}: children must be destroyed first"
        );
        if let Some(p) = n.parent.and_then(|parent| self.nodes.get_mut(&parent)) {
            p.children.retain(|&c| c != node);
        }
    }

    /// Records the stack and hides every screen but the top one (with the
    /// `hidden` prop, which [`tree`](Self::tree) honors), like a platform
    /// shows only the top screen.
    fn set_stack(&mut self, navigator: NodeId, screens: &[NodeId], transition: Transition) {
        self.record(Op::Stack(navigator, screens.to_vec(), transition));
        assert_eq!(
            self.node(navigator).kind,
            NodeKind::Navigator,
            "stack of {navigator}"
        );
        self.stacks.insert(navigator, screens.to_vec());
        let top = screens.len().saturating_sub(1);
        for (i, &s) in screens.iter().enumerate() {
            let n = self.node(s);
            assert_eq!(
                n.parent,
                Some(navigator),
                "{s} is not a child of {navigator}"
            );
            if i == top {
                n.props.remove("hidden");
            } else {
                n.props.insert("hidden".into(), PropValue::Bool(true));
            }
        }
    }

    fn screen_insets(&mut self, screen: NodeId) -> EdgeInsets {
        match &mut self.deferred {
            Some(cache) => cache.insets(screen, [0.0, 0.0]),
            None => self.screen_insets_now(screen),
        }
    }

    fn set_back_target(&mut self, navigator: Option<NodeId>) {
        self.back_target = navigator;
    }

    fn set_content_size(&mut self, node: NodeId, size: Size) {
        self.record(Op::ContentSize(node, size));
        let n = self.node(node);
        assert_eq!(n.kind, NodeKind::ScrollView, "content size of {node}");
        n.content = size;
    }

    /// Jumps, or starts an animation when animated scrolls are enabled,
    /// and queues the `Scroll` report.
    fn scroll_to(&mut self, node: NodeId, offset: f32, animated: bool) {
        self.record(Op::ScrollTo(node, offset, animated));
        let max = self.max_scroll(node);
        let to = offset.clamp(0.0, max);
        if animated && let Some(frames) = self.animate_frames {
            self.animation = Some(ScrollAnimation {
                node,
                from: self.node(node).offset,
                to,
                frames: frames.max(1),
                done: 0,
            });
            return;
        }
        self.node(node).offset = to;
        self.scrolled.push(node);
    }

    fn mount_root(&mut self, node: NodeId) {
        self.record(Op::MountRoot(node));
        self.root = Some(node);
    }

    fn request_flush(&mut self) {
        self.record(Op::RequestFlush);
    }

    #[cfg(feature = "hot-reload")]
    fn debug_tree(&self) -> Vec<nilk_core::hot::DebugNode> {
        use nilk_core::hot::{DebugFrame, DebugNode};
        fn walk(b: &MockBackend, id: NodeId) -> DebugNode {
            let n = &b.nodes[&id];
            let kind = format!("{:?}", n.kind);
            let text = match n.kind {
                NodeKind::Text => Some(n.text.clone()),
                NodeKind::Button => n.props.get("label").and_then(|v| {
                    if let PropValue::Str(s) = v {
                        Some(s.clone())
                    } else {
                        None
                    }
                }),
                NodeKind::TextField => n.props.get("value").and_then(|v| {
                    if let PropValue::Str(s) = v {
                        Some(s.clone())
                    } else {
                        None
                    }
                }),
                NodeKind::Image => n.props.get("src").and_then(|v| {
                    if let PropValue::Str(s) = v {
                        Some(s.clone())
                    } else {
                        None
                    }
                }),
                NodeKind::DatePicker => picker_value(&n.props),
                _ => None,
            };
            let frame = n.frame.map(|r| DebugFrame {
                x: r.x,
                y: r.y,
                width: r.width,
                height: r.height,
            });
            let children = if n.hidden() {
                Vec::new()
            } else {
                n.children.iter().map(|&c| walk(b, c)).collect()
            };
            DebugNode {
                id: id.0,
                kind,
                text,
                frame,
                children,
            }
        }
        match self.root {
            Some(root) => vec![walk(self, root)],
            None => Vec::new(),
        }
    }
}

/// A mounted app on a [`MockBackend`].
pub struct TestApp {
    pub dom: VirtualDom,
    pub backend: MockBackend,
    /// Changes go through a command buffer, as on Android, unless
    /// `NILK_DIRECT_OPS` is set: then straight to the backend.
    commands: Option<CommandBuffer>,
    /// With `NILK_DETACHED` set: the core runs as on its own thread, with
    /// a detached batch ([`CommandBuffer::batch_detached`]) and a backend
    /// that answers measurements from a cache, delivered afterwards like a
    /// platform does ([`VirtualDom::native_size_changed`]).
    detached: bool,
}

impl TestApp {
    fn unmounted(root: impl Into<Widget>) -> Self {
        let commands = std::env::var_os("NILK_DIRECT_OPS")
            .is_none()
            .then(CommandBuffer::new);
        let detached = commands.is_some() && std::env::var_os("NILK_DETACHED").is_some();
        Self::unmounted_with(root, commands, detached)
    }

    fn unmounted_with(
        root: impl Into<Widget>,
        commands: Option<CommandBuffer>,
        detached: bool,
    ) -> Self {
        let mut backend = MockBackend::new();
        if detached {
            backend.defer_measurements();
        }
        TestApp {
            dom: VirtualDom::new(root),
            backend,
            commands,
            detached,
        }
    }

    /// Runs `f` with the app and its backend: through a command buffer
    /// (applied when `f` returns) unless `NILK_DIRECT_OPS` is set.
    pub fn run<R>(&mut self, f: impl FnOnce(&mut VirtualDom, &mut dyn Backend) -> R) -> R {
        let TestApp {
            dom,
            backend,
            commands,
            detached,
        } = self;
        match commands {
            Some(commands) if *detached => {
                let result = {
                    let mut batched = commands.batch_detached(backend);
                    f(dom, &mut batched)
                };
                Self::deliver_measurements(dom, backend, commands);
                result
            }
            Some(commands) => {
                let mut batched = commands.batch(backend);
                let result = f(dom, &mut batched);
                batched.flush();
                result
            }
            None => f(dom, backend),
        }
    }

    /// Detached: delivers the measurements the backend lacked and flushes
    /// again, until none are missing, as the platform and the core's
    /// thread would; then records the flush the core asked for.
    fn deliver_measurements(
        dom: &mut VirtualDom,
        backend: &mut MockBackend,
        commands: &mut CommandBuffer,
    ) {
        for _ in 0..10 {
            let (nodes, insets) = backend.answer_measurements();
            if nodes.is_empty() && !insets {
                break;
            }
            let mut batched = commands.batch_detached(backend);
            for node in nodes {
                dom.native_size_changed(node);
            }
            if insets {
                dom.screen_insets_changed();
            }
            dom.flush(&mut batched);
        }
        if commands.take_flush_request() {
            backend.request_flush();
        }
    }
    /// Creates and mounts `root` (typically `App::new()`) in a
    /// [`WINDOW`]-sized window.
    pub fn new(root: impl Into<Widget>) -> Self {
        Self::with_window(root, WINDOW)
    }

    /// Like [`new`](Self::new), with the core run as on its own thread
    /// (what `NILK_DETACHED` does for every test): one detached buffer per
    /// call, and measurements of controls and screens delivered after it.
    pub fn detached(root: impl Into<Widget>) -> Self {
        let mut app = TestApp::unmounted_with(root, Some(CommandBuffer::new()), true);
        app.run(|dom, b| {
            dom.set_window(
                b,
                WindowMetrics {
                    size: WINDOW,
                    ..WindowMetrics::default()
                },
            );
            dom.rebuild(b);
        });
        app
    }

    /// Like [`new`](Self::new), in a window of `size`.
    pub fn with_window(root: impl Into<Widget>, size: Size) -> Self {
        let mut app = TestApp::unmounted(root);
        app.run(|dom, b| {
            dom.set_window(
                b,
                WindowMetrics {
                    size,
                    ..WindowMetrics::default()
                },
            );
            dom.rebuild(b);
        });
        app
    }

    /// Like [`new`](Self::new), with the system in `scheme` from the
    /// first render, as when the app starts in dark mode.
    pub fn with_color_scheme(root: impl Into<Widget>, scheme: nilk_core::ColorScheme) -> Self {
        let mut app = TestApp::unmounted(root);
        app.run(|dom, b| {
            dom.set_window(
                b,
                WindowMetrics {
                    size: WINDOW,
                    ..WindowMetrics::default()
                },
            );
            dom.set_color_scheme(b, scheme);
            dom.rebuild(b);
        });
        app
    }

    /// Like [`new`](Self::new), with the system text size at `scale` from
    /// the first render.
    pub fn with_text_scale(root: impl Into<Widget>, scale: f32) -> Self {
        let mut app = TestApp::unmounted(root);
        app.run(|dom, b| {
            dom.set_window(
                b,
                WindowMetrics {
                    size: WINDOW,
                    ..WindowMetrics::default()
                },
            );
            dom.set_text_scale(b, scale);
            dom.rebuild(b);
        });
        app
    }

    /// Mounts `root` as an app opened with deep link `url`, like a platform
    /// does when a link starts the app.
    pub fn opened_with(root: impl Into<Widget>, url: &str) -> Self {
        let mut app = TestApp::unmounted(root);
        app.run(|dom, b| {
            dom.set_window(
                b,
                WindowMetrics {
                    size: WINDOW,
                    ..WindowMetrics::default()
                },
            );
            dom.open_url(b, url);
            dom.rebuild(b);
        });
        app
    }

    /// Mounts `root` after restoring `saved` (from
    /// [`save_state`](Self::save_state)), like Android does when it recreates the app
    /// after stopping it: drop the first `TestApp` before calling this.
    pub fn restored(root: impl Into<Widget>, saved: &[u8]) -> Self {
        let mut app = TestApp::unmounted(root);
        app.run(|dom, b| {
            dom.set_window(
                b,
                WindowMetrics {
                    size: WINDOW,
                    ..WindowMetrics::default()
                },
            );
            dom.restore_state(saved);
            dom.rebuild(b);
        });
        app
    }

    /// [`restored`](Self::restored) for a root component given as a
    /// closure.
    pub fn with_restored(render: impl Fn() -> Widget + 'static, saved: &[u8]) -> Self {
        Self::restored(component_fn(render), saved)
    }

    /// The app's saved state, as the platform would keep it.
    pub fn save_state(&self) -> Vec<u8> {
        self.dom.save_state()
    }

    /// Reports the app going to or from the background, and flushes.
    pub fn set_app_state(&mut self, state: nilk_core::AppState) {
        self.run(|dom, b| dom.set_app_state(b, state));
        self.flush();
    }

    /// Switches the system between light and dark mode
    /// ([`use_color_scheme`](nilk_core::use_color_scheme)), and flushes.
    /// To render in dark mode from the start, use
    /// [`with_color_scheme`](Self::with_color_scheme).
    pub fn set_color_scheme(&mut self, scheme: nilk_core::ColorScheme) {
        self.run(|dom, b| dom.set_color_scheme(b, scheme));
        self.flush();
    }

    /// Changes the system text size ([`use_text_scale`](nilk_core::use_text_scale)):
    /// 2.0 is text twice as large. Text is measured again, and the app
    /// flushes. To start at a scale, use
    /// [`with_text_scale`](Self::with_text_scale).
    pub fn set_text_scale(&mut self, scale: f32) {
        self.run(|dom, b| dom.set_text_scale(b, scale));
        self.flush();
    }

    /// Opens the soft keyboard, `height` logical pixels tall from the
    /// window's bottom edge ([`use_keyboard_inset`](nilk_core::use_keyboard_inset)),
    /// and flushes: screens lay their content out above it.
    pub fn show_keyboard(&mut self, height: f32) {
        self.run(|dom, b| dom.set_keyboard_inset(b, height));
        self.flush();
    }

    /// Closes the soft keyboard, and flushes.
    pub fn hide_keyboard(&mut self) {
        self.show_keyboard(0.0);
    }

    /// Reports a memory warning, and flushes.
    pub fn memory_warning(&mut self) {
        self.run(|dom, b| dom.memory_warning(b));
        self.flush();
    }

    /// Reports a new window size (e.g. a rotation) and flushes.
    pub fn resize(&mut self, size: Size) {
        let window = WindowMetrics {
            size,
            ..self.dom.window()
        };
        self.run(|dom, b| dom.set_window(b, window));
        self.flush();
    }

    /// Reports new window metrics (size, scale, safe area) and flushes.
    pub fn set_window(&mut self, window: WindowMetrics) {
        self.run(|dom, b| dom.set_window(b, window));
        self.flush();
    }

    /// The frame of native view `id`.
    pub fn frame(&self, id: NodeId) -> Rect {
        self.backend.frame(id)
    }

    /// Mounts a root component given as a closure (it may use hooks).
    pub fn with(render: impl Fn() -> Widget + 'static) -> Self {
        Self::new(component_fn(render))
    }

    /// Operations since the last call, in their compact text form.
    pub fn log(&mut self) -> Vec<String> {
        self.backend.take_ops().iter().map(Op::to_string).collect()
    }

    /// Like [`log`](Self::log) without `frame` ops: for tests about the
    /// diff rather than layout.
    pub fn diff_log(&mut self) -> Vec<String> {
        self.backend
            .take_ops()
            .iter()
            .filter(|op| !matches!(op, Op::Frame(..)))
            .map(Op::to_string)
            .collect()
    }

    /// The back button (Android), then flushes: `true` if the app handled
    /// it (`false`: the platform would leave the app).
    pub fn back(&mut self) -> bool {
        let handled = self.run(|dom, b| dom.back(b));
        self.flush();
        handled
    }

    /// Delivers a press to `node` (like the platform does). Does not flush.
    pub fn press(&mut self, node: NodeId) {
        assert!(
            self.run(|dom, b| dom.handle_event(b, node, Event::Press(PressEvent))),
            "no press handler on {node}"
        );
    }

    /// The user picks tab `index` in the `n`th tab bar (depth-first).
    pub fn select_tab(&mut self, n: usize, index: usize) {
        let tabs = self.nth(NodeKind::Tabs, n);
        self.send(tabs, Event::TabSelected(index));
    }

    /// The user pops the `n`th navigator (depth-first) natively, as with
    /// iOS's back button or swipe, leaving `left` screens.
    pub fn pop_natively(&mut self, n: usize, left: usize) {
        let nav = self.nth(NodeKind::Navigator, n);
        // The platform shows the screen below itself before telling the core.
        let stack = self
            .backend
            .stacks
            .get_mut(&nav)
            .expect("navigator has a stack");
        stack.truncate(left.max(1));
        let top = *stack.last().expect("a screen is left");
        self.backend.node(top).props.remove("hidden");
        self.send(nav, Event::NavigatorPopped(left));
    }

    /// Opens the app with `url`, as a platform does for a deep link; then
    /// flushes.
    pub fn open_url(&mut self, url: &str) {
        self.run(|dom, b| dom.open_url(b, url));
        self.flush();
    }

    /// Presses the button whose label is `label`, then flushes.
    pub fn press_button(&mut self, label: &str) {
        let id = self.button(label);
        self.press(id);
        self.flush();
    }

    /// Runs `f` (e.g. signal writes from outside the app), then schedules
    /// and flushes like the platform would.
    pub fn update(&mut self, f: impl FnOnce()) {
        f();
        self.run(|dom, b| dom.schedule(b));
        self.flush();
    }

    /// What the platform does when its main loop runs the requested flush,
    /// then reports scrolls done by `scroll_to` (and flushes again). With
    /// [`animate_scrolls`](Self::animate_scrolls), each call moves an
    /// animated scroll one frame first.
    pub fn flush(&mut self) {
        self.run(|dom, b| dom.flush(b));
        self.backend.advance_scroll_animation();
        self.settle_scrolls();
    }

    /// Advances an animated scroll by one frame and flushes, so a test can
    /// check a scroll-linked value partway through (see
    /// [`animate_scrolls`](Self::animate_scrolls)).
    pub fn step_scroll(&mut self) {
        assert!(
            self.backend.animating(),
            "no animated scroll in progress (enable it with animate_scrolls)"
        );
        self.flush();
    }

    /// Runs an animated scroll to its end, one frame per flush.
    pub fn finish_scroll(&mut self) {
        let mut guard = 0;
        while self.backend.animating() {
            self.flush();
            guard += 1;
            assert!(guard < 10_000, "scroll animation did not finish");
        }
    }

    /// Makes `animate_to`-style scrolls move over `steps` frames instead of
    /// jumping: each [`flush`](Self::flush) reports the next offset, so a
    /// test can check a scroll-linked value partway. Off by default (an
    /// animated scroll jumps like any other); `steps` is at least 1.
    pub fn animate_scrolls(&mut self, steps: u32) {
        self.backend.animate_frames = Some(steps.max(1));
    }

    /// Reports queued scrolls and flushes until the app settles.
    fn settle_scrolls(&mut self) {
        for _ in 0..100 {
            let scrolled = std::mem::take(&mut self.backend.scrolled);
            if scrolled.is_empty() {
                return;
            }
            for node in scrolled {
                if self.backend.nodes.contains_key(&node) {
                    self.report_scroll(node);
                }
            }
            self.run(|dom, b| dom.flush(b));
        }
        panic!("scrolling did not settle");
    }

    /// Waits for the async tasks the app started (`spawn`, `use_future`,
    /// `use_resource`) to finish, applies their results and flushes,
    /// repeating while results start more tasks. Tasks waiting for calls
    /// held with [`MockPlatform::hold`] can't finish until the test answers
    /// them: it returns once only those are left. Panics after 5 seconds.
    pub fn settle(&mut self) {
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(5);
        let busy = || nilk_core::task::in_flight() > mock::held_waiting();
        loop {
            // A task can make a held call at any time, so check again
            // every few milliseconds rather than wait for every task.
            while busy() {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                nilk_core::task::wait_idle(left.min(Duration::from_millis(10)));
            }
            self.flush();
            if !busy() && !nilk_core::task::wait_idle(Duration::ZERO) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "tasks did not finish within 5 seconds"
            );
        }
    }

    /// Delivers an event to `node` and flushes; panics without a handler.
    pub fn send(&mut self, node: NodeId, event: Event) {
        let kind = event.kind();
        assert!(
            self.run(|dom, b| dom.handle_event(b, node, event)),
            "no {kind:?} handler on {node}"
        );
        self.flush();
    }

    /// Taps `node` (a `GestureDetector`) at `(x, y)` within it.
    pub fn tap(&mut self, node: NodeId, x: f32, y: f32) {
        self.send(
            node,
            Event::Tap(TapEvent {
                local_position: Offset { dx: x, dy: y },
            }),
        );
    }

    /// Double-taps `node` (a `GestureDetector`) at `(x, y)` within it.
    pub fn double_tap(&mut self, node: NodeId, x: f32, y: f32) {
        self.send(
            node,
            Event::DoubleTap(TapEvent {
                local_position: Offset { dx: x, dy: y },
            }),
        );
    }

    /// Long-presses `node` (a `GestureDetector`) at `(x, y)` within it.
    pub fn long_press(&mut self, node: NodeId, x: f32, y: f32) {
        self.send(
            node,
            Event::LongPress(TapEvent {
                local_position: Offset { dx: x, dy: y },
            }),
        );
    }

    /// Reports that image `node` loaded with its natural `size` and flushes.
    pub fn load_image(&mut self, node: NodeId, size: Size) {
        self.send(node, Event::ImageLoaded(size));
    }

    /// Reports that image `node` failed to load with `message` and flushes.
    pub fn fail_image(&mut self, node: NodeId, message: &str) {
        self.send(node, Event::ImageFailed(message.into()));
    }

    /// Drags `node` (a `GestureDetector`) by `deltas`: start, an update per
    /// delta, end.
    pub fn drag(&mut self, node: NodeId, deltas: &[(f32, f32)]) {
        let mut at = Offset::ZERO;
        let event = |at: Offset, dx: f32, dy: f32| DragEvent {
            local_position: at,
            delta: Offset { dx, dy },
            velocity: Offset::ZERO,
        };
        // Phases without a handler are skipped, as on a device.
        self.deliver(node, Event::PanStart(event(at, 0.0, 0.0)));
        for &(dx, dy) in deltas {
            at = Offset {
                dx: at.dx + dx,
                dy: at.dy + dy,
            };
            self.deliver(node, Event::PanUpdate(event(at, dx, dy)));
        }
        self.deliver(node, Event::PanEnd(event(at, 0.0, 0.0)));
    }

    fn deliver(&mut self, node: NodeId, event: Event) {
        if self.backend.listens(node, event.kind()) {
            self.send(node, event);
        }
    }

    /// The user edits text field `node` so that it shows `text`.
    pub fn type_text(&mut self, node: NodeId, text: &str) {
        // The native field changes before it reports.
        self.backend
            .node(node)
            .props
            .insert("value".into(), PropValue::Str(text.into()));
        self.send(node, Event::TextChanged(text.into()));
    }

    /// The keyboard's action button on text field `node`.
    pub fn submit(&mut self, node: NodeId) {
        let text = match self.backend.prop(node, "value") {
            Some(PropValue::Str(s)) => s.clone(),
            _ => String::new(),
        };
        self.send(node, Event::TextSubmitted(text));
    }

    /// The user scrolls scroll view `node` to `offset` (clamped); a drag
    /// stops an animated scroll on it, as on a device.
    pub fn scroll(&mut self, node: NodeId, offset: f32) {
        self.backend.cancel_scroll_animation(node);
        let max = self.backend.max_scroll(node);
        self.backend.node(node).offset = offset.clamp(0.0, max);
        self.report_scroll(node);
        self.flush();
    }

    fn report_scroll(&mut self, node: NodeId) {
        let event = Event::Scroll(ScrollEvent {
            offset: self.backend.scroll_offset(node),
            max_scroll_extent: self.backend.max_scroll(node),
        });
        self.run(|dom, b| dom.handle_event(b, node, event));
    }

    /// The text field (`n`th, depth-first).
    pub fn field(&self, n: usize) -> NodeId {
        self.nth(NodeKind::TextField, n)
    }

    /// The date picker (`n`th, depth-first).
    pub fn date_picker(&self, n: usize) -> NodeId {
        self.nth(NodeKind::DatePicker, n)
    }

    /// The user picks day `date` in date picker `node`; then flushes.
    pub fn pick_date(&mut self, node: NodeId, date: nilk_core::Date) {
        // The native picker changes before it reports.
        self.backend
            .node(node)
            .props
            .insert("date".into(), PropValue::Int(nilk_core::encode_date(date)));
        self.send(node, Event::DateChanged(date));
    }

    /// The user picks time `time` in date picker `node`; then flushes.
    pub fn pick_time(&mut self, node: NodeId, time: nilk_core::Time) {
        self.backend
            .node(node)
            .props
            .insert("time".into(), PropValue::Int(nilk_core::encode_time(time)));
        self.send(node, Event::TimeChanged(time));
    }

    /// The day date picker `node` shows, if it has one.
    pub fn picker_date(&self, node: NodeId) -> Option<nilk_core::Date> {
        match self.backend.prop(node, "date") {
            Some(PropValue::Int(v)) => nilk_core::decode_date(*v),
            _ => None,
        }
    }

    /// The time date picker `node` shows, if it has one.
    pub fn picker_time(&self, node: NodeId) -> Option<nilk_core::Time> {
        match self.backend.prop(node, "time") {
            Some(PropValue::Int(v)) => nilk_core::decode_time(*v),
            _ => None,
        }
    }

    /// The scroll view (`n`th, depth-first).
    pub fn scroll_view(&self, n: usize) -> NodeId {
        self.nth(NodeKind::ScrollView, n)
    }

    /// The `n`th node of `kind`, depth-first.
    pub fn nth(&self, kind: NodeKind, n: usize) -> NodeId {
        *self
            .backend
            .all(kind)
            .get(n)
            .unwrap_or_else(|| panic!("no {kind:?} #{n}\n{}", self.backend.tree()))
    }

    pub fn button(&self, label: &str) -> NodeId {
        self.backend
            .find(|k, _, p| {
                k == NodeKind::Button && p.get("label") == Some(&PropValue::Str(label.into()))
            })
            .unwrap_or_else(|| panic!("no button labelled {label:?}\n{}", self.backend.tree()))
    }

    pub fn text_node(&self, text: &str) -> NodeId {
        self.backend
            .find(|k, t, _| k == NodeKind::Text && t == text)
            .unwrap_or_else(|| panic!("no text {text:?}\n{}", self.backend.tree()))
    }

    pub fn tree(&self) -> String {
        self.backend.tree()
    }

    /// The native tree without frames.
    pub fn shape(&self) -> String {
        self.backend.shape()
    }
}

#[cfg(all(test, feature = "hot-reload"))]
mod debug_tree_tests {
    use super::*;
    use nilk_core::hot::DebugNode;

    fn flatten(node: &DebugNode, out: &mut Vec<(String, Option<String>)>) {
        out.push((node.kind.clone(), node.text.clone()));
        for c in &node.children {
            flatten(c, out);
        }
    }

    #[test]
    fn debug_tree_on_empty_backend_is_empty() {
        let b = MockBackend::new();
        let nodes = b.debug_tree();
        assert!(nodes.is_empty(), "expected empty tree, got {nodes:?}");
    }

    #[test]
    fn debug_tree_text_node() {
        let mut b = MockBackend::new();
        // Directly drive the backend to create a Text node with content.
        let root_id = NodeId(1);
        let text_id = NodeId(2);
        b.create_node(root_id, NodeKind::View);
        b.create_node(text_id, NodeKind::Text);
        b.insert_child(root_id, text_id, 0);
        b.set_text(text_id, "hello");
        b.set_frame(
            root_id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 360.0,
                height: 100.0,
            },
        );
        b.set_frame(
            text_id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 20.0,
            },
        );
        b.mount_root(root_id);
        // Discard recorded ops — we only care about the tree.
        let _ = b.take_ops();

        let nodes = b.debug_tree();
        let mut flat = Vec::new();
        for n in &nodes {
            flatten(n, &mut flat);
        }
        assert!(
            flat.iter()
                .any(|(k, t)| k == "Text" && t.as_deref() == Some("hello")),
            "expected Text \"hello\" in {flat:?}"
        );
    }

    #[test]
    fn debug_tree_button_shows_label() {
        let mut b = MockBackend::new();
        let root_id = NodeId(1);
        let btn_id = NodeId(2);
        b.create_node(root_id, NodeKind::View);
        b.create_node(btn_id, NodeKind::Button);
        b.set_prop(btn_id, "label", &PropValue::Str("click me".into()));
        b.insert_child(root_id, btn_id, 0);
        b.set_frame(
            root_id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 360.0,
                height: 56.0,
            },
        );
        b.set_frame(
            btn_id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 80.0,
                height: 40.0,
            },
        );
        b.mount_root(root_id);
        let _ = b.take_ops();

        let nodes = b.debug_tree();
        let mut flat = Vec::new();
        for n in &nodes {
            flatten(n, &mut flat);
        }
        assert!(
            flat.iter()
                .any(|(k, t)| k == "Button" && t.as_deref() == Some("click me")),
            "expected Button \"click me\" in {flat:?}"
        );
    }

    #[test]
    fn debug_tree_frames_present() {
        let mut b = MockBackend::new();
        let root_id = NodeId(1);
        b.create_node(root_id, NodeKind::View);
        b.set_frame(
            root_id,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 360.0,
                height: 640.0,
            },
        );
        b.mount_root(root_id);
        let _ = b.take_ops();

        let nodes = b.debug_tree();
        assert!(
            nodes.iter().any(|n| n.frame.is_some()),
            "expected at least one node with a frame"
        );
    }
}

/// A date picker's value for the tree: `2026-12-24`, `09:30`, or both.
fn picker_value(props: &BTreeMap<String, PropValue>) -> Option<String> {
    let date = match props.get("date") {
        Some(PropValue::Int(v)) => nilk_core::decode_date(*v),
        _ => None,
    };
    let time = match props.get("time") {
        Some(PropValue::Int(v)) => nilk_core::decode_time(*v),
        _ => None,
    };
    match (date, time) {
        (Some(d), Some(t)) => Some(format!("{d} {t}")),
        (Some(d), None) => Some(d.to_string()),
        (None, Some(t)) => Some(t.to_string()),
        (None, None) => None,
    }
}
