//! Command buffers: the native-tree changes of one flush as one compact
//! binary buffer, applied with one call.
//!
//! [`CommandBuffer::batch`] wraps a backend in a [`Batched`] backend that
//! encodes each change (`create_node`, `set_prop`, ...) into the buffer
//! instead of applying it. [`Batched::flush`] hands the whole buffer to the
//! backend's [`Backend::apply_commands`]: one call (on Android, one JNI call)
//! per flush instead of one per change. Calls that return a value pass
//! through: `measure_text` and `measure_texts` directly, `measure_node` and
//! `screen_insets` after the buffer is applied (they read the native views).
//!
//! The default `apply_commands` decodes the buffer ([`replay`]) and calls the
//! backend's own methods, so every backend accepts buffers; a platform
//! overrides it to decode on its side of the bridge.
//!
//! # Format
//!
//! Little-endian. A buffer is a sequence of commands, each an opcode byte
//! and its arguments. `id` is a node id (8 bytes), `str` a `u32` byte
//! length and UTF-8 bytes, `bool` one byte (0 or 1).
//!
//! | Op | Command | Arguments |
//! |---:|---|---|
//! | 0 | reset | (forget the names defined so far) |
//! | 1 | name | `u16` index, `str` name |
//! | 2 | create | `id`, `u8` kind |
//! | 3 | set prop | `id`, `u16` name index, `u8` tag, value |
//! | 4 | style | `id`, `u8` slot, value |
//! | 5 | set text | `id`, `str` |
//! | 6 | set text layout | `id`, layout |
//! | 7 | insert | parent `id`, child `id`, `u32` index |
//! | 8 | remove | parent `id`, child `id` |
//! | 9 | frames | `u32` count, then per frame `id`, `f32` x, y, width, height |
//! | 10 | listen | `id`, `u8` event kind, `bool` enabled |
//! | 11 | destroy | `id` |
//! | 12 | content size | `id`, `f32` width, height |
//! | 13 | scroll to | `id`, `f32` offset, `bool` animated |
//! | 14 | stack | navigator `id`, `u32` count, screen `id`s, `u8` transition |
//! | 15 | back target | `bool` present, `id` if present |
//! | 16 | mount root | `id` |
//! | 17 | request flush | |
//!
//! Prop names are interned: the first use of a name defines it (`name`)
//! and props refer to it by index. A new [`CommandBuffer`] starts with
//! `reset`.
//!
//! - Node kinds: 0 View, 1 Text, 2 Button, 3 Image, 4 TextField,
//!   5 ScrollView, 6 Navigator, 7 Screen, 8 Tabs, 9 DatePicker.
//! - Prop tags: 0 unset, 1 `str`, 2 `i64`, 3 `f64`, 4 `bool`.
//! - Style slots: 0 background (`u32` ARGB), 1 opacity (`f32`), 2 clip
//!   (`bool` present, then `f32` top-left, top-right, bottom-right,
//!   bottom-left radius), 3 decoration (below), 4 transform (seven `f32`:
//!   translate x, y, scale x, y, rotate, rotate x, y), 5 z index (`u32`
//!   of an `i32`), 6 clip shape (`u8` 0 none, 1 oval, 2 path: a `u32`
//!   verb count, then each `u8` verb (0 move, 1 line, 2 quad, 3 cubic,
//!   4 close) and its 2, 2, 4, 6 or 0 `f32`s), 7 shader mask (`bool`
//!   present, then a decoration with only its gradient), 8 color filter
//!   (`u8` 0 none, 1 mode: `u32` ARGB and `u8` blend mode in `BlendMode`'s
//!   order; 2 matrix: 20 `f32`).
//! - Event kinds: in [`EventKind`]'s order, from 0 (Press) to 15
//!   (TimeChange).
//! - Transitions: 0 none, 1 push, 2 pop.
//!
//! A text style is a `u16` mask of the fields present (bit 0 color, 1 size,
//! 2 weight, 3 italic, 4 letter spacing, 5 height, 6 decoration, 7 family,
//! 8 word spacing, 9 decoration color, 10 decoration style, 11 shadow,
//! 12 max font scale) and then those fields: `u32` ARGB, `f32`, `u16`,
//! `bool`, `f32`, `f32`, `u8` (0 none, 1 underline, 2 line-through, 3
//! both), `str`, `f32`, `u32` ARGB, `u8` (0 solid, 1 double, 2 dotted, 3
//! dashed, 4 wavy), `u32` ARGB with `f32` dx, dy and blur radius, and
//! `f32`.
//!
//! A text layout is its paragraph style, a `u32` run count, each run's
//! `str` text and style, then `u8` align (0 left, 1 right, 2 center,
//! 3 justify, 4 start, 5 end), `bool` and `u32` max lines, `u8` overflow
//! (0 clip, 1 ellipsis, 2 visible), `bool` soft wrap and `u8` width basis
//! (0 parent, 1 longest line).
//!
//! A decoration is a `u8` mask (bit 0 color, 1 gradient, 2 border,
//! 3 radius, 4 circle) and then: the `u32` color; the gradient's `f32`
//! begin x, y and end x, y, `u32` color count and colors, `bool` stops
//! present and `u32` count and `f32` stops; the border's top, right,
//! bottom and left sides as `u32` color and `f32` width; the radius as four
//! `f32`; and always a `u32` shadow count, then per shadow `u32` color and
//! `f32` dx, dy, blur, spread.
//!
//! Events from the platform come back batched too ([`decode_events`]): per
//! event an `i64` node id, an `i32` platform event kind, four `f32`
//! arguments, and an `i32` text length (negative: no text) and that many
//! UTF-8 bytes. What the kind and arguments mean is the platform's.
//!
//! A batch of texts to measure ([`encode_texts`], for
//! [`Backend::measure_texts`]) is, per text, its layout and an `f32` max
//! width (negative: none).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use crate::backend::{Backend, EventKind, NodeId, NodeKind, PropValue, Transition};
use crate::decoration::{
    Border, BorderSide, BoxDecoration, BoxShadow, BoxShape, Gradient, LinearGradient, Offset,
    RadialGradient, SweepGradient,
};
use crate::layout::{Alignment, EdgeInsets, Rect, Size};
use crate::style::{
    BlendMode, BorderRadius, ClipShape, Color, ColorFilter, PathVerb, ShapePath, StyleProp,
};

/// `BlendMode`s by their `u8` code (declaration order).
const BLEND_MODES: [BlendMode; 29] = {
    use BlendMode::*;
    [
        Clear, Src, Dst, SrcOver, DstOver, SrcIn, DstIn, SrcOut, DstOut, SrcATop, DstATop, Xor,
        Plus, Modulate, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight,
        SoftLight, Difference, Exclusion, Multiply, Hue, Saturation, Color, Luminosity,
    ]
};
use crate::text::{
    FontStyle, FontWeight, TextAlign, TextDecoration, TextDecorationStyle, TextLayout,
    TextOverflow, TextRun, TextShadow, TextStyle, TextWidthBasis,
};

/// `texts` encoded as a batch to measure (see the module docs).
pub fn encode_texts(texts: &[(&TextLayout, Option<f32>)]) -> Vec<u8> {
    let mut e = CommandBuffer::encoder();
    for (layout, max_width) in texts {
        e.text_layout(layout);
        e.f32(max_width.unwrap_or(-1.0));
    }
    e.bytes
}

/// One event of a batch from the platform (see the module docs).
#[derive(Clone, Debug, PartialEq)]
pub struct RawEvent {
    pub node: NodeId,
    /// The platform's code for the kind of event.
    pub kind: i32,
    /// The platform's arguments (positions, deltas, indices, ...).
    pub abcd: [f32; 4],
    pub text: Option<String>,
}

/// The first `count` events encoded in `bytes`, in order; fewer if `bytes`
/// ends before them (a malformed batch).
pub fn decode_events(bytes: &[u8], count: usize) -> Vec<RawEvent> {
    fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (head, rest) = bytes.split_at_checked(n)?;
        *bytes = rest;
        Some(head)
    }
    fn four(bytes: &mut &[u8]) -> Option<[u8; 4]> {
        take(bytes, 4)?.try_into().ok()
    }
    fn event(bytes: &mut &[u8]) -> Option<RawEvent> {
        let node = u64::from_le_bytes(take(bytes, 8)?.try_into().ok()?);
        let kind = i32::from_le_bytes(four(bytes)?);
        let mut abcd = [0f32; 4];
        for v in &mut abcd {
            *v = f32::from_le_bytes(four(bytes)?);
        }
        let text = match usize::try_from(i32::from_le_bytes(four(bytes)?)) {
            Ok(n) => Some(String::from_utf8_lossy(take(bytes, n)?).into_owned()),
            Err(_) => None,
        };
        Some(RawEvent {
            node: NodeId(node),
            kind,
            abcd,
            text,
        })
    }
    let mut bytes = bytes;
    // Each event takes at least 32 bytes: don't trust `count` to allocate.
    let mut out = Vec::with_capacity(count.min(bytes.len() / 32));
    for _ in 0..count {
        match event(&mut bytes) {
            Some(e) => out.push(e),
            None => break,
        }
    }
    out
}

/// Opcodes (see the module docs).
pub mod op {
    pub const RESET: u8 = 0;
    pub const NAME: u8 = 1;
    pub const CREATE: u8 = 2;
    pub const PROP: u8 = 3;
    pub const STYLE: u8 = 4;
    pub const TEXT: u8 = 5;
    pub const TEXT_LAYOUT: u8 = 6;
    pub const INSERT: u8 = 7;
    pub const REMOVE: u8 = 8;
    pub const FRAMES: u8 = 9;
    pub const LISTEN: u8 = 10;
    pub const DESTROY: u8 = 11;
    pub const CONTENT_SIZE: u8 = 12;
    pub const SCROLL_TO: u8 = 13;
    pub const STACK: u8 = 14;
    pub const BACK_TARGET: u8 = 15;
    pub const MOUNT_ROOT: u8 = 16;
    pub const REQUEST_FLUSH: u8 = 17;
}

/// The commands not yet applied, and the prop names the native side knows.
/// Keep one per native tree, for as long as the tree lives.
pub struct CommandBuffer {
    bytes: Vec<u8>,
    names: HashMap<String, u16>,
    /// A detached batch asked for a flush (see [`CommandBuffer::batch_detached`]).
    flush_requested: bool,
}

impl Default for CommandBuffer {
    fn default() -> Self {
        CommandBuffer::new()
    }
}

impl CommandBuffer {
    /// An empty buffer; its first command tells the native side to forget
    /// the names of any earlier buffer.
    pub fn new() -> CommandBuffer {
        CommandBuffer {
            bytes: vec![op::RESET],
            names: HashMap::new(),
            flush_requested: false,
        }
    }

    /// The encoded commands not yet applied.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Wraps `target`: changes made through the result are buffered, and
    /// applied with one call when it is flushed or dropped.
    pub fn batch<'a>(&'a mut self, target: &'a mut dyn Backend) -> Batched<'a> {
        Batched {
            buf: self,
            target,
            detached: false,
        }
    }

    /// Like [`batch`](Self::batch), for a target that applies the buffer on
    /// another thread than the one it is encoded on. All the changes go out
    /// in one buffer, at the flush: measuring a control or a screen's insets
    /// doesn't apply what is buffered first (the target answers from what
    /// it knows), so the other thread never shows a half-made change. And
    /// [`request_flush`](Backend::request_flush) is not sent to the target
    /// but noted, for [`take_flush_request`](Self::take_flush_request): the
    /// encoding thread schedules its own next flush.
    pub fn batch_detached<'a>(&'a mut self, target: &'a mut dyn Backend) -> Batched<'a> {
        Batched {
            buf: self,
            target,
            detached: true,
        }
    }

    /// Whether a detached batch asked for a flush since the last call.
    pub fn take_flush_request(&mut self) -> bool {
        std::mem::take(&mut self.flush_requested)
    }

    fn encoder() -> CommandBuffer {
        CommandBuffer {
            bytes: Vec::new(),
            names: HashMap::new(),
            flush_requested: false,
        }
    }

    fn name(&mut self, name: &str) -> u16 {
        if let Some(&i) = self.names.get(name) {
            return i;
        }
        let i = u16::try_from(self.names.len()).expect("more than 65,535 prop names");
        self.names.insert(name.to_owned(), i);
        self.u8(op::NAME);
        self.u16(i);
        self.str(name);
        i
    }

    fn u8(&mut self, v: u8) {
        self.bytes.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.bytes.push(v as u8);
    }
    fn u16(&mut self, v: u16) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }
    fn len(&mut self, n: usize) {
        self.u32(u32::try_from(n).expect("command too large"));
    }
    fn i64(&mut self, v: i64) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }
    fn id(&mut self, id: NodeId) {
        self.bytes.extend_from_slice(&id.0.to_le_bytes());
    }
    fn str(&mut self, s: &str) {
        self.len(s.len());
        self.bytes.extend_from_slice(s.as_bytes());
    }

    fn text_style(&mut self, s: &TextStyle) {
        let mask = [
            s.color.is_some(),
            s.font_size.is_some(),
            s.font_weight.is_some(),
            s.font_style.is_some(),
            s.letter_spacing.is_some(),
            s.height.is_some(),
            s.decoration.is_some(),
            s.font_family.is_some(),
            s.word_spacing.is_some(),
            s.decoration_color.is_some(),
            s.decoration_style.is_some(),
            s.shadow.is_some(),
            s.max_font_scale.is_some(),
        ]
        .iter()
        .enumerate()
        .fold(0u16, |m, (i, &on)| m | ((on as u16) << i));
        self.u16(mask);
        if let Some(c) = s.color {
            self.u32(c.0);
        }
        if let Some(v) = s.font_size {
            self.f32(v);
        }
        if let Some(w) = s.font_weight {
            self.u16(w.0);
        }
        if let Some(f) = s.font_style {
            self.bool(f == FontStyle::Italic);
        }
        if let Some(v) = s.letter_spacing {
            self.f32(v);
        }
        if let Some(v) = s.height {
            self.f32(v);
        }
        if let Some(d) = s.decoration {
            self.u8(match d {
                TextDecoration::None => 0,
                TextDecoration::Underline => 1,
                TextDecoration::LineThrough => 2,
                TextDecoration::UnderlineLineThrough => 3,
            });
        }
        if let Some(f) = &s.font_family {
            self.str(f);
        }
        if let Some(v) = s.word_spacing {
            self.f32(v);
        }
        if let Some(c) = s.decoration_color {
            self.u32(c.0);
        }
        if let Some(d) = s.decoration_style {
            self.u8(match d {
                TextDecorationStyle::Solid => 0,
                TextDecorationStyle::Double => 1,
                TextDecorationStyle::Dotted => 2,
                TextDecorationStyle::Dashed => 3,
                TextDecorationStyle::Wavy => 4,
            });
        }
        if let Some(sh) = s.shadow {
            self.u32(sh.color.0);
            self.f32(sh.offset.dx);
            self.f32(sh.offset.dy);
            self.f32(sh.blur_radius);
        }
        if let Some(m) = s.max_font_scale {
            self.f32(m);
        }
    }

    fn text_layout(&mut self, l: &TextLayout) {
        self.text_style(&l.style);
        self.len(l.runs.len());
        for run in &l.runs {
            self.str(&run.text);
            self.text_style(&run.style);
        }
        self.u8(match l.align {
            TextAlign::Left => 0,
            TextAlign::Right => 1,
            TextAlign::Center => 2,
            TextAlign::Justify => 3,
            TextAlign::Start => 4,
            TextAlign::End => 5,
        });
        self.bool(l.max_lines.is_some());
        self.u32(l.max_lines.unwrap_or(0));
        self.u8(match l.overflow {
            TextOverflow::Clip => 0,
            TextOverflow::Ellipsis => 1,
            TextOverflow::Visible => 2,
        });
        self.bool(l.soft_wrap);
        self.u8(match l.width_basis {
            TextWidthBasis::Parent => 0,
            TextWidthBasis::LongestLine => 1,
        });
    }

    fn radius(&mut self, r: &BorderRadius) {
        for v in [r.top_left, r.top_right, r.bottom_right, r.bottom_left] {
            self.f32(v);
        }
    }

    fn decoration(&mut self, d: &BoxDecoration) {
        let mask = (d.color.is_some() as u8)
            | ((d.gradient.is_some() as u8) << 1)
            | ((d.border.is_some() as u8) << 2)
            | ((d.border_radius.is_some() as u8) << 3)
            | (((d.shape == BoxShape::Circle) as u8) << 4);
        self.u8(mask);
        if let Some(c) = d.color {
            self.u32(c.0);
        }
        if let Some(g) = &d.gradient {
            // The kind, then four numbers: begin and end (linear), centre
            // and radius (radial), centre and angles (sweep).
            let (kind, v) = match g {
                Gradient::Linear(g) => (0, [g.begin.x, g.begin.y, g.end.x, g.end.y]),
                Gradient::Radial(g) => (1, [g.center.x, g.center.y, g.radius, 0.0]),
                Gradient::Sweep(g) => (2, [g.center.x, g.center.y, g.start_angle, g.end_angle]),
            };
            self.u8(kind);
            for v in v {
                self.f32(v);
            }
            self.len(g.colors().len());
            for c in g.colors() {
                self.u32(c.0);
            }
            self.bool(g.stops().is_some());
            if let Some(stops) = g.stops() {
                self.len(stops.len());
                for &s in stops {
                    self.f32(s);
                }
            }
        }
        if let Some(b) = &d.border {
            for side in [b.top, b.right, b.bottom, b.left] {
                self.u32(side.color.0);
                self.f32(side.width);
            }
        }
        if let Some(r) = &d.border_radius {
            self.radius(r);
        }
        self.len(d.box_shadow.len());
        for s in &d.box_shadow {
            self.u32(s.color.0);
            for v in [s.offset.dx, s.offset.dy, s.blur_radius, s.spread_radius] {
                self.f32(v);
            }
        }
    }
}

/// A backend whose changes are buffered (see [`CommandBuffer::batch`]).
pub struct Batched<'a> {
    buf: &'a mut CommandBuffer,
    target: &'a mut dyn Backend,
    /// See [`CommandBuffer::batch_detached`].
    detached: bool,
}

impl Batched<'_> {
    /// Applies the buffered commands with one call to the target's
    /// [`Backend::apply_commands`]. Does nothing when none are buffered.
    pub fn flush(&mut self) {
        // A buffer holding only `reset` still goes out: the native side
        // must forget the names of an earlier buffer before a later one.
        if self.buf.bytes.is_empty() {
            return;
        }
        self.target.apply_commands(&self.buf.bytes);
        self.buf.bytes.clear();
    }
}

impl Drop for Batched<'_> {
    fn drop(&mut self) {
        // While unwinding from a panic the commands may describe a tree
        // half-built: applying them could panic again and abort.
        if !std::thread::panicking() {
            self.flush();
        }
    }
}

impl Backend for Batched<'_> {
    fn create_node(&mut self, id: NodeId, kind: NodeKind) {
        self.buf.u8(op::CREATE);
        self.buf.id(id);
        self.buf.u8(kind_code(kind));
    }

    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
        let name = self.buf.name(name);
        let b = &mut *self.buf;
        b.u8(op::PROP);
        b.id(node);
        b.u16(name);
        match value {
            PropValue::Unset => b.u8(0),
            PropValue::Str(s) => {
                b.u8(1);
                b.str(s);
            }
            PropValue::Int(i) => {
                b.u8(2);
                b.i64(*i);
            }
            PropValue::Float(f) => {
                b.u8(3);
                b.f64(*f);
            }
            PropValue::Bool(v) => {
                b.u8(4);
                b.bool(*v);
            }
        }
    }

    fn set_style_prop(&mut self, node: NodeId, prop: &StyleProp) {
        let b = &mut *self.buf;
        b.u8(op::STYLE);
        b.id(node);
        match prop {
            StyleProp::Background(c) => {
                b.u8(0);
                b.u32(c.0);
            }
            StyleProp::Opacity(o) => {
                b.u8(1);
                b.f32(*o);
            }
            StyleProp::Clip(r) => {
                b.u8(2);
                b.bool(r.is_some());
                b.radius(&r.unwrap_or_default());
            }
            StyleProp::Decoration(d) => {
                b.u8(3);
                b.decoration(d);
            }
            StyleProp::Transform(t) => {
                b.u8(4);
                for v in t.values() {
                    b.f32(v);
                }
            }
            StyleProp::ZIndex(z) => {
                b.u8(5);
                b.u32(*z as u32);
            }
            StyleProp::ClipShape(shape) => {
                b.u8(6);
                match shape {
                    None => b.u8(0),
                    Some(ClipShape::Oval) => b.u8(1),
                    Some(ClipShape::Path(p)) => {
                        b.u8(2);
                        b.len(p.verbs.len());
                        for v in &p.verbs {
                            let (tag, values): (u8, &[f32]) = match v {
                                PathVerb::MoveTo(x, y) => (0, &[*x, *y]),
                                PathVerb::LineTo(x, y) => (1, &[*x, *y]),
                                PathVerb::QuadTo(a, c, x, y) => (2, &[*a, *c, *x, *y]),
                                PathVerb::CubicTo(a, c, d, e, x, y) => {
                                    (3, &[*a, *c, *d, *e, *x, *y])
                                }
                                PathVerb::Close => (4, &[]),
                            };
                            b.u8(tag);
                            for v in values {
                                b.f32(*v);
                            }
                        }
                    }
                }
            }
            StyleProp::ShaderMask(g) => {
                b.u8(7);
                b.bool(g.is_some());
                if let Some(g) = g {
                    b.decoration(&BoxDecoration {
                        gradient: Some(g.clone()),
                        ..BoxDecoration::default()
                    });
                }
            }
            StyleProp::ColorFilter(f) => {
                b.u8(8);
                match f {
                    None => b.u8(0),
                    Some(ColorFilter::Mode(c, m)) => {
                        b.u8(1);
                        b.u32(c.0);
                        b.u8(*m as u8);
                    }
                    Some(ColorFilter::Matrix(m)) => {
                        b.u8(2);
                        for v in m {
                            b.f32(*v);
                        }
                    }
                }
            }
        }
    }

    fn set_text(&mut self, node: NodeId, text: &str) {
        self.buf.u8(op::TEXT);
        self.buf.id(node);
        self.buf.str(text);
    }

    fn set_text_layout(&mut self, node: NodeId, layout: &TextLayout) {
        self.buf.u8(op::TEXT_LAYOUT);
        self.buf.id(node);
        self.buf.text_layout(layout);
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        self.buf.u8(op::INSERT);
        self.buf.id(parent);
        self.buf.id(child);
        self.buf.len(index);
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        self.buf.u8(op::REMOVE);
        self.buf.id(parent);
        self.buf.id(child);
    }

    fn set_frame(&mut self, node: NodeId, frame: Rect) {
        self.set_frames(&[(node, frame)]);
    }

    fn set_frames(&mut self, frames: &[(NodeId, Rect)]) {
        let b = &mut *self.buf;
        b.u8(op::FRAMES);
        b.len(frames.len());
        for (node, f) in frames {
            b.id(*node);
            for v in [f.x, f.y, f.width, f.height] {
                b.f32(v);
            }
        }
    }

    fn measure_text(&mut self, text: &TextLayout, max_width: Option<f32>) -> Size {
        // Reads no view: no need to apply the buffer first.
        self.target.measure_text(text, max_width)
    }

    fn measure_texts(&mut self, texts: &[(&TextLayout, Option<f32>)]) -> Vec<Size> {
        self.target.measure_texts(texts)
    }

    fn measure_node(&mut self, node: NodeId, max_width: Option<f32>) -> Size {
        // The view must exist and have its props.
        if !self.detached {
            self.flush();
        }
        self.target.measure_node(node, max_width)
    }

    fn forget_measure(&mut self, node: NodeId, destroyed: bool) {
        self.target.forget_measure(node, destroyed);
    }

    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
        self.buf.u8(op::LISTEN);
        self.buf.id(node);
        self.buf.u8(event_code(event));
        self.buf.bool(enabled);
    }

    fn destroy_node(&mut self, node: NodeId) {
        self.buf.u8(op::DESTROY);
        self.buf.id(node);
    }

    fn set_content_size(&mut self, node: NodeId, size: Size) {
        self.buf.u8(op::CONTENT_SIZE);
        self.buf.id(node);
        self.buf.f32(size.width);
        self.buf.f32(size.height);
    }

    fn scroll_to(&mut self, node: NodeId, offset: f32, animated: bool) {
        self.buf.u8(op::SCROLL_TO);
        self.buf.id(node);
        self.buf.f32(offset);
        self.buf.bool(animated);
    }

    fn set_stack(&mut self, navigator: NodeId, screens: &[NodeId], transition: Transition) {
        let b = &mut *self.buf;
        b.u8(op::STACK);
        b.id(navigator);
        b.len(screens.len());
        for s in screens {
            b.id(*s);
        }
        b.u8(match transition {
            Transition::Push => 1,
            Transition::Pop => 2,
            _ => 0,
        });
    }

    fn screen_insets(&mut self, screen: NodeId) -> EdgeInsets {
        // The screen must exist, in its navigator.
        if !self.detached {
            self.flush();
        }
        self.target.screen_insets(screen)
    }

    fn set_back_target(&mut self, navigator: Option<NodeId>) {
        self.buf.u8(op::BACK_TARGET);
        self.buf.bool(navigator.is_some());
        if let Some(n) = navigator {
            self.buf.id(n);
        }
    }

    fn mount_root(&mut self, node: NodeId) {
        self.buf.u8(op::MOUNT_ROOT);
        self.buf.id(node);
    }

    fn request_flush(&mut self) {
        if self.detached {
            self.buf.flush_requested = true;
        } else {
            self.buf.u8(op::REQUEST_FLUSH);
        }
    }

    fn waker(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        self.target.waker()
    }

    fn hot_waker(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        self.target.hot_waker()
    }

    fn apply_commands(&mut self, commands: &[u8]) {
        // Commands encoded elsewhere: keep the order with ours.
        self.flush();
        self.target.apply_commands(commands);
    }
}

fn kind_code(kind: NodeKind) -> u8 {
    match kind {
        NodeKind::View => 0,
        NodeKind::Text => 1,
        NodeKind::Button => 2,
        NodeKind::Image => 3,
        NodeKind::TextField => 4,
        NodeKind::ScrollView => 5,
        NodeKind::Navigator => 6,
        NodeKind::Screen => 7,
        NodeKind::Tabs => 8,
        NodeKind::DatePicker => 9,
    }
}

const KINDS: [NodeKind; 10] = [
    NodeKind::View,
    NodeKind::Text,
    NodeKind::Button,
    NodeKind::Image,
    NodeKind::TextField,
    NodeKind::ScrollView,
    NodeKind::Navigator,
    NodeKind::Screen,
    NodeKind::Tabs,
    NodeKind::DatePicker,
];

const EVENTS: [EventKind; 16] = [
    EventKind::Press,
    EventKind::Tap,
    EventKind::DoubleTap,
    EventKind::LongPress,
    EventKind::PanStart,
    EventKind::PanUpdate,
    EventKind::PanEnd,
    EventKind::TextChanged,
    EventKind::TextSubmitted,
    EventKind::Scroll,
    EventKind::ImageLoad,
    EventKind::Layout,
    EventKind::NavigatorPop,
    EventKind::TabSelect,
    EventKind::DateChange,
    EventKind::TimeChange,
];

fn event_code(event: EventKind) -> u8 {
    EVENTS
        .iter()
        .position(|&e| e == event)
        .expect("every event kind has a code") as u8
}

thread_local! {
    /// The prop names defined by the buffers replayed on this thread.
    // The initializer is already `const`; clippy 1.100 still flags it on
    // Android.
    #[allow(clippy::missing_const_for_thread_local)]
    static NAMES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Decodes `commands` and applies them by calling `b`'s methods: the
/// default [`Backend::apply_commands`].
///
/// # Panics
///
/// If `commands` is not a well-formed buffer from [`CommandBuffer`].
pub fn replay<B: Backend + ?Sized>(commands: &[u8], b: &mut B) {
    let mut r = Reader { b: commands, at: 0 };
    while r.at < commands.len() {
        let code = r.u8();
        match code {
            op::RESET => NAMES.with_borrow_mut(Vec::clear),
            op::NAME => {
                let i = r.u16() as usize;
                let name = r.str().to_owned();
                NAMES.with_borrow_mut(|n| {
                    assert_eq!(i, n.len(), "prop names out of order");
                    n.push(name);
                });
            }
            op::CREATE => {
                let id = r.id();
                let kind = KINDS[r.u8() as usize];
                b.create_node(id, kind);
            }
            op::PROP => {
                let id = r.id();
                let name = r.u16() as usize;
                let value = match r.u8() {
                    0 => PropValue::Unset,
                    1 => PropValue::Str(r.str().to_owned()),
                    2 => PropValue::Int(r.i64()),
                    3 => PropValue::Float(r.f64()),
                    4 => PropValue::Bool(r.bool()),
                    t => panic!("bad prop tag {t}"),
                };
                NAMES.with_borrow(|n| b.set_prop(id, &n[name], &value));
            }
            op::STYLE => {
                let id = r.id();
                let prop = match r.u8() {
                    0 => StyleProp::Background(Color(r.u32())),
                    1 => StyleProp::Opacity(r.f32()),
                    2 => {
                        let present = r.bool();
                        let radius = r.radius();
                        StyleProp::Clip(present.then_some(radius))
                    }
                    3 => StyleProp::Decoration(r.decoration()),
                    4 => StyleProp::Transform(crate::style::ViewTransform::from_values(
                        std::array::from_fn(|_| r.f32()),
                    )),
                    5 => StyleProp::ZIndex(r.u32() as i32),
                    6 => StyleProp::ClipShape(match r.u8() {
                        0 => None,
                        1 => Some(ClipShape::Oval),
                        _ => {
                            let n = r.u32() as usize;
                            let verbs = (0..n)
                                .map(|_| match r.u8() {
                                    0 => PathVerb::MoveTo(r.f32(), r.f32()),
                                    1 => PathVerb::LineTo(r.f32(), r.f32()),
                                    2 => PathVerb::QuadTo(r.f32(), r.f32(), r.f32(), r.f32()),
                                    3 => PathVerb::CubicTo(
                                        r.f32(),
                                        r.f32(),
                                        r.f32(),
                                        r.f32(),
                                        r.f32(),
                                        r.f32(),
                                    ),
                                    _ => PathVerb::Close,
                                })
                                .collect();
                            Some(ClipShape::Path(ShapePath { verbs }))
                        }
                    }),
                    7 => StyleProp::ShaderMask(if r.bool() {
                        r.decoration().gradient
                    } else {
                        None
                    }),
                    8 => StyleProp::ColorFilter(match r.u8() {
                        0 => None,
                        1 => {
                            let c = Color(r.u32());
                            Some(ColorFilter::Mode(c, BLEND_MODES[r.u8() as usize]))
                        }
                        _ => Some(ColorFilter::Matrix(std::array::from_fn(|_| r.f32()))),
                    }),
                    s => panic!("bad style slot {s}"),
                };
                b.set_style_prop(id, &prop);
            }
            op::TEXT => {
                let id = r.id();
                let text = r.str();
                b.set_text(id, text);
            }
            op::TEXT_LAYOUT => {
                let id = r.id();
                let layout = r.text_layout();
                b.set_text_layout(id, &layout);
            }
            op::INSERT => {
                let (parent, child) = (r.id(), r.id());
                let index = r.u32() as usize;
                b.insert_child(parent, child, index);
            }
            op::REMOVE => {
                let (parent, child) = (r.id(), r.id());
                b.remove_child(parent, child);
            }
            op::FRAMES => {
                let n = r.u32() as usize;
                let frames: Vec<(NodeId, Rect)> = (0..n)
                    .map(|_| {
                        let id = r.id();
                        (id, Rect::new(r.f32(), r.f32(), r.f32(), r.f32()))
                    })
                    .collect();
                b.set_frames(&frames);
            }
            op::LISTEN => {
                let id = r.id();
                let event = EVENTS[r.u8() as usize];
                let enabled = r.bool();
                b.set_event_handler(id, event, enabled);
            }
            op::DESTROY => {
                let id = r.id();
                b.destroy_node(id);
            }
            op::CONTENT_SIZE => {
                let id = r.id();
                let size = Size::new(r.f32(), r.f32());
                b.set_content_size(id, size);
            }
            op::SCROLL_TO => {
                let id = r.id();
                let offset = r.f32();
                let animated = r.bool();
                b.scroll_to(id, offset, animated);
            }
            op::STACK => {
                let nav = r.id();
                let n = r.u32() as usize;
                let screens: Vec<NodeId> = (0..n).map(|_| r.id()).collect();
                let transition = match r.u8() {
                    1 => Transition::Push,
                    2 => Transition::Pop,
                    _ => Transition::None,
                };
                b.set_stack(nav, &screens, transition);
            }
            op::BACK_TARGET => {
                let target = r.bool().then(|| r.id());
                b.set_back_target(target);
            }
            op::MOUNT_ROOT => {
                let id = r.id();
                b.mount_root(id);
            }
            op::REQUEST_FLUSH => b.request_flush(),
            c => panic!("bad command {c} at byte {}", r.at - 1),
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let s = &self.b[self.at..self.at + n];
        self.at += n;
        s
    }
    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }
    fn bool(&mut self) -> bool {
        self.u8() != 0
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take(2).try_into().expect("2 bytes"))
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().expect("4 bytes"))
    }
    fn i64(&mut self) -> i64 {
        i64::from_le_bytes(self.take(8).try_into().expect("8 bytes"))
    }
    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.take(4).try_into().expect("4 bytes"))
    }
    fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.take(8).try_into().expect("8 bytes"))
    }
    fn id(&mut self) -> NodeId {
        NodeId(u64::from_le_bytes(
            self.take(8).try_into().expect("8 bytes"),
        ))
    }
    fn str(&mut self) -> &'a str {
        let n = self.u32() as usize;
        std::str::from_utf8(self.take(n)).expect("UTF-8")
    }

    fn text_style(&mut self) -> TextStyle {
        let mask = self.u16();
        let has = |bit: u16| mask & (1 << bit) != 0;
        TextStyle {
            color: has(0).then(|| Color(self.u32())),
            font_size: has(1).then(|| self.f32()),
            font_weight: has(2).then(|| FontWeight(self.u16())),
            font_style: has(3).then(|| {
                if self.bool() {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                }
            }),
            letter_spacing: has(4).then(|| self.f32()),
            height: has(5).then(|| self.f32()),
            decoration: has(6).then(|| match self.u8() {
                1 => TextDecoration::Underline,
                2 => TextDecoration::LineThrough,
                3 => TextDecoration::UnderlineLineThrough,
                _ => TextDecoration::None,
            }),
            font_family: has(7).then(|| self.str().to_owned()),
            word_spacing: has(8).then(|| self.f32()),
            decoration_color: has(9).then(|| Color(self.u32())),
            decoration_style: has(10).then(|| match self.u8() {
                1 => TextDecorationStyle::Double,
                2 => TextDecorationStyle::Dotted,
                3 => TextDecorationStyle::Dashed,
                4 => TextDecorationStyle::Wavy,
                _ => TextDecorationStyle::Solid,
            }),
            shadow: has(11).then(|| TextShadow {
                color: Color(self.u32()),
                offset: Offset {
                    dx: self.f32(),
                    dy: self.f32(),
                },
                blur_radius: self.f32(),
            }),
            max_font_scale: has(12).then(|| self.f32()),
            font_family_fallback: Vec::new(),
        }
    }

    fn text_layout(&mut self) -> TextLayout {
        let style = self.text_style();
        let n = self.u32() as usize;
        let runs = (0..n)
            .map(|_| {
                let text = self.str().to_owned();
                TextRun {
                    text,
                    style: self.text_style(),
                }
            })
            .collect();
        let align = match self.u8() {
            0 => TextAlign::Left,
            1 => TextAlign::Right,
            2 => TextAlign::Center,
            3 => TextAlign::Justify,
            5 => TextAlign::End,
            _ => TextAlign::Start,
        };
        let has_max = self.bool();
        let max = self.u32();
        let overflow = match self.u8() {
            1 => TextOverflow::Ellipsis,
            2 => TextOverflow::Visible,
            _ => TextOverflow::Clip,
        };
        let soft_wrap = self.bool();
        let width_basis = match self.u8() {
            1 => TextWidthBasis::LongestLine,
            _ => TextWidthBasis::Parent,
        };
        TextLayout {
            runs,
            style,
            align,
            max_lines: has_max.then_some(max),
            overflow,
            soft_wrap,
            width_basis,
        }
    }

    fn radius(&mut self) -> BorderRadius {
        BorderRadius {
            top_left: self.f32(),
            top_right: self.f32(),
            bottom_right: self.f32(),
            bottom_left: self.f32(),
        }
    }

    fn decoration(&mut self) -> BoxDecoration {
        let mask = self.u8();
        let has = |bit: u8| mask & (1 << bit) != 0;
        let color = has(0).then(|| Color(self.u32()));
        let gradient = has(1).then(|| {
            let kind = self.u8();
            let v: [f32; 4] = std::array::from_fn(|_| self.f32());
            let n = self.u32() as usize;
            let colors = (0..n).map(|_| Color(self.u32())).collect();
            let stops = self.bool().then(|| {
                let n = self.u32() as usize;
                (0..n).map(|_| self.f32()).collect()
            });
            let point = |x, y| Alignment { x, y };
            match kind {
                0 => Gradient::Linear(LinearGradient {
                    begin: point(v[0], v[1]),
                    end: point(v[2], v[3]),
                    colors,
                    stops,
                }),
                1 => Gradient::Radial(RadialGradient {
                    center: point(v[0], v[1]),
                    radius: v[2],
                    colors,
                    stops,
                }),
                _ => Gradient::Sweep(SweepGradient {
                    center: point(v[0], v[1]),
                    start_angle: v[2],
                    end_angle: v[3],
                    colors,
                    stops,
                }),
            }
        });
        let border = has(2).then(|| {
            let mut side = || BorderSide {
                color: Color(self.u32()),
                width: self.f32(),
            };
            Border {
                top: side(),
                right: side(),
                bottom: side(),
                left: side(),
            }
        });
        let border_radius = has(3).then(|| self.radius());
        let n = self.u32() as usize;
        let box_shadow = (0..n)
            .map(|_| BoxShadow {
                color: Color(self.u32()),
                offset: Offset {
                    dx: self.f32(),
                    dy: self.f32(),
                },
                blur_radius: self.f32(),
                spread_radius: self.f32(),
            })
            .collect();
        BoxDecoration {
            color,
            gradient,
            border,
            border_radius,
            box_shadow,
            shape: if has(4) {
                BoxShape::Circle
            } else {
                BoxShape::Rectangle
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records each call, in a form that shows every argument.
    #[derive(Default)]
    struct Log(Vec<String>);

    impl Backend for Log {
        fn create_node(&mut self, id: NodeId, kind: NodeKind) {
            self.0.push(format!("create {id:?} {kind:?}"));
        }
        fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
            self.0.push(format!("prop {node:?} {name} {value:?}"));
        }
        fn set_style_prop(&mut self, node: NodeId, prop: &StyleProp) {
            self.0.push(format!("style {node:?} {prop:?}"));
        }
        fn set_text(&mut self, node: NodeId, text: &str) {
            self.0.push(format!("text {node:?} {text:?}"));
        }
        fn set_text_layout(&mut self, node: NodeId, layout: &TextLayout) {
            self.0.push(format!("layout {node:?} {layout:?}"));
        }
        fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
            self.0.push(format!("insert {parent:?} {child:?} {index}"));
        }
        fn remove_child(&mut self, parent: NodeId, child: NodeId) {
            self.0.push(format!("remove {parent:?} {child:?}"));
        }
        fn set_frame(&mut self, node: NodeId, frame: Rect) {
            self.0.push(format!("frame {node:?} {frame:?}"));
        }
        fn measure_text(&mut self, _: &TextLayout, _: Option<f32>) -> Size {
            self.0.push("measure_text".into());
            Size::new(10, 10)
        }
        fn measure_node(&mut self, node: NodeId, _: Option<f32>) -> Size {
            self.0.push(format!("measure_node {node:?}"));
            Size::new(10, 10)
        }
        fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
            self.0.push(format!("listen {node:?} {event:?} {enabled}"));
        }
        fn destroy_node(&mut self, node: NodeId) {
            self.0.push(format!("destroy {node:?}"));
        }
        fn set_content_size(&mut self, node: NodeId, size: Size) {
            self.0.push(format!("content {node:?} {size:?}"));
        }
        fn scroll_to(&mut self, node: NodeId, offset: f32, animated: bool) {
            self.0.push(format!("scroll {node:?} {offset} {animated}"));
        }
        fn set_stack(&mut self, nav: NodeId, screens: &[NodeId], t: Transition) {
            self.0.push(format!("stack {nav:?} {screens:?} {t:?}"));
        }
        fn set_back_target(&mut self, navigator: Option<NodeId>) {
            self.0.push(format!("back {navigator:?}"));
        }
        fn mount_root(&mut self, node: NodeId) {
            self.0.push(format!("root {node:?}"));
        }
        fn request_flush(&mut self) {
            self.0.push("request_flush".into());
        }
    }

    /// Every kind of call, with the values that are easy to get wrong.
    fn script(b: &mut dyn Backend) {
        let n = NodeId(u64::MAX - 1);
        for kind in KINDS {
            b.create_node(NodeId(1), kind);
        }
        for value in [
            PropValue::Unset,
            PropValue::Str("héllo ✓".into()),
            PropValue::Str(String::new()),
            PropValue::Int(i64::MIN),
            PropValue::Float(-0.5),
            PropValue::Bool(true),
        ] {
            b.set_prop(n, "label", &value);
            b.set_prop(n, "enabled", &value);
        }
        b.set_style_prop(n, &StyleProp::Background(Color(0)));
        b.set_style_prop(n, &StyleProp::Opacity(0.25));
        b.set_style_prop(n, &StyleProp::Clip(None));
        b.set_style_prop(n, &StyleProp::ClipShape(Some(ClipShape::Oval)));
        b.set_style_prop(
            n,
            &StyleProp::ClipShape(Some(ClipShape::Path(
                ShapePath::new()
                    .move_to(0.5, 0.0)
                    .line_to(1.0, 1.0)
                    .quad_to(0.5, 0.8, 0.0, 1.0)
                    .cubic_to(0.1, 0.2, 0.3, 0.4, 0.5, 0.0)
                    .close(),
            ))),
        );
        b.set_style_prop(n, &StyleProp::ClipShape(None));
        b.set_style_prop(
            n,
            &StyleProp::ShaderMask(Some(
                LinearGradient::new([Color(0xFF00_0000), Color(0)]).into(),
            )),
        );
        b.set_style_prop(n, &StyleProp::ShaderMask(None));
        b.set_style_prop(
            n,
            &StyleProp::ColorFilter(Some(ColorFilter::Mode(Color(5), BlendMode::Luminosity))),
        );
        b.set_style_prop(n, &StyleProp::ColorFilter(Some(ColorFilter::grayscale())));
        b.set_style_prop(n, &StyleProp::ColorFilter(None));
        b.set_style_prop(n, &StyleProp::Clip(Some(BorderRadius::circular(4.0))));
        b.set_style_prop(n, &StyleProp::Decoration(BoxDecoration::default()));
        b.set_style_prop(
            n,
            &StyleProp::Transform(
                crate::style::ViewTransform::new()
                    .translate(3, -4)
                    .scale_x(1.5)
                    .rotate(30)
                    .rotate_y(-10),
            ),
        );
        b.set_style_prop(n, &StyleProp::ZIndex(-2));
        // Transparent, so `is_empty`: must still arrive as it was.
        b.set_style_prop(
            n,
            &StyleProp::Decoration(BoxDecoration::new().color(Color(0x00FF_0000))),
        );
        let gradient = LinearGradient::new([Color(1), Color(2), Color(3)]);
        b.set_style_prop(
            n,
            &StyleProp::Decoration(BoxDecoration {
                color: Some(Color(0xFF00_FF00)),
                gradient: Some(gradient.clone().into()),
                border: Some(Border::all(Color(5), 2.0)),
                border_radius: Some(BorderRadius::circular(8.0)),
                box_shadow: vec![BoxShadow::default(), BoxShadow::default()],
                shape: BoxShape::Circle,
            }),
        );
        b.set_style_prop(
            n,
            &StyleProp::Decoration(BoxDecoration {
                gradient: Some(
                    LinearGradient {
                        stops: Some(vec![0.0, 0.9]),
                        ..gradient
                    }
                    .into(),
                ),
                ..BoxDecoration::default()
            }),
        );
        b.set_style_prop(
            n,
            &StyleProp::Decoration(
                BoxDecoration::new().gradient(
                    RadialGradient::new([Color(1), Color(2)])
                        .center(Alignment::TOP_LEFT)
                        .radius(0.8),
                ),
            ),
        );
        b.set_style_prop(
            n,
            &StyleProp::Decoration(
                BoxDecoration::new().gradient(
                    SweepGradient::new([Color(1), Color(2), Color(3)])
                        .start_angle(90.0)
                        .end_angle(270.0)
                        .stops([0.0, 0.5, 1.0]),
                ),
            ),
        );
        b.set_text(n, "");
        b.set_text(n, "line\nline");
        let style = TextStyle {
            color: Some(Color(7)),
            font_size: Some(13.5),
            font_weight: Some(FontWeight(700)),
            font_style: Some(FontStyle::Italic),
            letter_spacing: Some(-1.0),
            height: Some(1.5),
            decoration: Some(TextDecoration::UnderlineLineThrough),
            word_spacing: Some(3.0),
            decoration_color: Some(Color(9)),
            decoration_style: Some(TextDecorationStyle::Wavy),
            shadow: Some(TextShadow::new().offset(Offset::new(1, 2)).blur_radius(4)),
            font_family: Some("serif".into()),
            font_family_fallback: Vec::new(),
            max_font_scale: Some(1.25),
        };
        let mut layout = TextLayout {
            runs: vec![
                TextRun {
                    text: "a".into(),
                    style: TextStyle::default(),
                },
                TextRun {
                    text: "b".into(),
                    style: style.clone(),
                },
            ],
            style,
            ..TextLayout::default()
        };
        b.set_text_layout(n, &layout);
        layout.align = TextAlign::End;
        layout.max_lines = Some(0);
        layout.overflow = TextOverflow::Ellipsis;
        layout.soft_wrap = false;
        layout.width_basis = TextWidthBasis::LongestLine;
        b.set_text_layout(n, &layout);
        b.insert_child(NodeId(1), n, 3);
        b.remove_child(NodeId(1), n);
        b.set_frames(&[]);
        b.set_frames(&[
            (n, Rect::new(0.5, -1.0, 10.0, 0.0)),
            (NodeId(1), Rect::new(1.0, 2.0, 3.0, 4.0)),
        ]);
        for event in EVENTS {
            b.set_event_handler(n, event, event != EventKind::Tap);
        }
        b.set_content_size(n, Size::new(1.5, 2.5));
        b.scroll_to(n, 12.0, true);
        b.set_stack(n, &[], Transition::None);
        b.set_stack(n, &[NodeId(1), n], Transition::Push);
        b.set_stack(n, &[n], Transition::Pop);
        b.set_back_target(None);
        b.set_back_target(Some(n));
        b.mount_root(n);
        b.request_flush();
        b.destroy_node(n);
    }

    #[test]
    fn a_buffer_replays_exactly_the_calls_made() {
        let mut direct = Log::default();
        script(&mut direct);

        let mut replayed = Log::default();
        let mut buf = CommandBuffer::new();
        {
            let mut b = buf.batch(&mut replayed);
            script(&mut b);
        }
        assert!(buf.bytes().is_empty(), "applied on drop");
        assert_eq!(replayed.0, direct.0);
    }

    #[test]
    fn values_are_read_back_after_a_flush() {
        let mut log = Log::default();
        let mut buf = CommandBuffer::new();
        let mut b = buf.batch(&mut log);
        b.create_node(NodeId(1), NodeKind::Button);
        b.set_prop(NodeId(1), "label", &PropValue::Str("OK".into()));
        // Measuring a node applies what is buffered first, so the view has
        // its label; measuring text reads no view.
        b.measure_text(&TextLayout::default(), None);
        b.measure_node(NodeId(1), None);
        drop(b);
        assert_eq!(
            log.0,
            [
                "measure_text",
                "create NodeId(1) Button",
                "prop NodeId(1) label Str(\"OK\")",
                "measure_node NodeId(1)",
            ]
        );
    }

    #[test]
    fn a_detached_batch_sends_one_buffer_and_keeps_flush_requests() {
        let mut log = Log::default();
        let mut buf = CommandBuffer::new();
        let mut b = buf.batch_detached(&mut log);
        b.create_node(NodeId(1), NodeKind::Button);
        // Answered from what the target knows: nothing is applied yet.
        b.measure_node(NodeId(1), None);
        b.screen_insets(NodeId(1));
        b.request_flush();
        b.set_prop(NodeId(1), "label", &PropValue::Str("OK".into()));
        drop(b);
        assert_eq!(
            log.0,
            [
                "measure_node NodeId(1)",
                "create NodeId(1) Button",
                "prop NodeId(1) label Str(\"OK\")",
            ]
        );
        assert!(buf.take_flush_request());
        assert!(!buf.take_flush_request(), "taken once");
    }

    #[test]
    fn names_are_sent_once_per_buffer_lifetime() {
        let mut log = Log::default();
        let mut buf = CommandBuffer::new();
        let mut b = buf.batch(&mut log);
        b.set_prop(NodeId(1), "label", &PropValue::Bool(true));
        drop(b);
        assert!(buf.bytes().is_empty());
        let mut b = buf.batch(&mut log);
        b.set_prop(NodeId(1), "label", &PropValue::Bool(false));
        // op, id, name index, tag, value: no name definition the second time.
        assert_eq!(b.buf.bytes.len(), 1 + 8 + 2 + 1 + 1);
        drop(b);
        // A new buffer starts again, and the names it uses are sent again.
        let mut fresh = CommandBuffer::new();
        let mut b = fresh.batch(&mut log);
        b.set_prop(NodeId(1), "label", &PropValue::Bool(true));
        drop(b);
        assert_eq!(
            log.0,
            [
                "prop NodeId(1) label Bool(true)",
                "prop NodeId(1) label Bool(false)",
                "prop NodeId(1) label Bool(true)",
            ]
        );
    }

    /// One event encoded as the platform queues it.
    fn queued(node: u64, kind: i32, abcd: [f32; 4], text: Option<&str>) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&node.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        for v in abcd {
            out.extend_from_slice(&v.to_le_bytes());
        }
        match text {
            Some(t) => {
                out.extend_from_slice(&(t.len() as i32).to_le_bytes());
                out.extend_from_slice(t.as_bytes());
            }
            None => out.extend_from_slice(&(-1i32).to_le_bytes()),
        }
        out
    }

    #[test]
    fn event_batches_decode_in_order() {
        let mut bytes = queued(7, 1, [1.0, 2.0, 3.0, 4.0], None);
        bytes.extend(queued(9, 7, [0.0; 4], Some("héllo")));
        bytes.extend(queued(u64::MAX, 7, [0.0; 4], Some("")));
        assert_eq!(
            decode_events(&bytes, 3),
            [
                RawEvent {
                    node: NodeId(7),
                    kind: 1,
                    abcd: [1.0, 2.0, 3.0, 4.0],
                    text: None,
                },
                RawEvent {
                    node: NodeId(9),
                    kind: 7,
                    abcd: [0.0; 4],
                    text: Some("héllo".into()),
                },
                RawEvent {
                    node: NodeId(u64::MAX),
                    kind: 7,
                    abcd: [0.0; 4],
                    text: Some(String::new()),
                },
            ]
        );
    }

    #[test]
    fn a_truncated_event_batch_keeps_the_whole_events() {
        let mut bytes = queued(1, 0, [0.0; 4], None);
        let second = queued(2, 7, [0.0; 4], Some("cut"));
        bytes.extend_from_slice(&second[..second.len() - 1]);
        let events = decode_events(&bytes, 2);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].node, NodeId(1));
        assert!(decode_events(&bytes, 0).is_empty());
        assert_eq!(decode_events(&bytes, usize::MAX).len(), 1);
    }
}
