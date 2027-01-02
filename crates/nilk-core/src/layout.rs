//! Layout: Flutter's layout vocabulary, computed with Taffy (flexbox/grid).
//!
//! Every element widget has a Taffy node. Widgets that only arrange their
//! children (`Row`, `Column`, `Padding`, ...) have no native view; their
//! offsets are added into the frames of the native views below them.
//!
//! # Flutter constraints on top of flexbox
//! Flutter passes constraints down: *tight* (exactly this size), *loose*
//! (at most this size) or *unbounded*. Nilk tracks the same three modes per
//! axis for every node ([`Mode`]) and turns them into flexbox properties:
//! a node *fills* an axis when its parent gives it a tight constraint, or a
//! loose one and the node wants to expand (an `Align`, or a `Column`'s main
//! axis with `MainAxisSize::Max`). Filling is `flex_grow: 1` along a
//! single-child box's (vertical) main axis and `align_self: stretch` across
//! it. What this does not emulate is documented in the README ("Known
//! differences from Flutter").

use std::fmt;

use crate::interactive::BoxFit;
use crate::style::ViewTransform;

/// A value in logical pixels (dp on Android, points on iOS). Implemented for
/// the number types, so both `16` and `16.0` work.
pub trait IntoDp {
    fn into_dp(self) -> f32;
}

macro_rules! into_dp {
    ($($t:ty),*) => {$(
        impl IntoDp for $t {
            fn into_dp(self) -> f32 {
                self as f32
            }
        }
    )*};
}
into_dp!(i32, i64, u32, u64, usize, f32, f64);

/// A layout dimension: logical pixels (`Dp`) or a percentage of the parent
/// (`Percent`, where `50.0` is `50%`).
///
/// Plain numbers (`16`, `16.0`) convert to `Dimension::Dp` via
/// [`IntoDimension`]; use [`pct`] or [`Dimension::percent`] for percentages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dimension {
    /// Logical pixels (dp on Android, points on iOS).
    Dp(f32),
    /// Percentage of the parent's size along that axis (`50.0` is `50%`).
    Percent(f32),
}

impl Dimension {
    /// Logical pixels (`dp`).
    pub fn dp(v: impl IntoDp) -> Dimension {
        Dimension::Dp(v.into_dp())
    }

    /// Percentage of the parent's size (`50` is `50%`).
    pub fn percent(v: impl IntoDp) -> Dimension {
        Dimension::Percent(v.into_dp())
    }

    pub(crate) fn to_taffy(self) -> taffy::Dimension {
        match self {
            Dimension::Dp(v) => taffy::Dimension::length(v),
            Dimension::Percent(p) => taffy::Dimension::percent(p / 100.0),
        }
    }

    pub(crate) fn to_taffy_lpa(self) -> taffy::LengthPercentageAuto {
        match self {
            Dimension::Dp(v) => taffy::LengthPercentageAuto::length(v),
            Dimension::Percent(p) => taffy::LengthPercentageAuto::percent(p / 100.0),
        }
    }

    pub(crate) fn to_taffy_max_lpa(self) -> taffy::LengthPercentageAuto {
        match self {
            Dimension::Dp(v) if v.is_finite() => taffy::LengthPercentageAuto::length(v),
            Dimension::Percent(p) if p.is_finite() => {
                taffy::LengthPercentageAuto::percent(p / 100.0)
            }
            _ => taffy::LengthPercentageAuto::auto(),
        }
    }
}

/// Shorthand for [`Dimension::percent`]: `pct(50)` is `50%` of the parent.
pub fn pct(v: impl IntoDp) -> Dimension {
    Dimension::percent(v)
}

/// A value accepted where a [`Dimension`] is expected: plain numbers (as
/// logical pixels) or a [`Dimension`] such as `pct(50)`.
pub trait IntoDimension {
    fn into_dimension(self) -> Dimension;
}

impl IntoDimension for Dimension {
    fn into_dimension(self) -> Dimension {
        self
    }
}

impl<T: IntoDp> IntoDimension for T {
    fn into_dimension(self) -> Dimension {
        Dimension::Dp(self.into_dp())
    }
}

/// A width and a height in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const ZERO: Size = Size {
        width: 0.0,
        height: 0.0,
    };

    pub fn new(width: impl IntoDp, height: impl IntoDp) -> Size {
        Size {
            width: width.into_dp(),
            height: height.into_dp(),
        }
    }
}

/// A frame: position relative to the parent native view, and size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }
}

impl fmt::Display for Rect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{} {}x{}", self.x, self.y, self.width, self.height)
    }
}

/// Space around a box, as in Flutter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeInsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl EdgeInsets {
    pub const ZERO: EdgeInsets = EdgeInsets {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    /// The same inset on all four sides.
    pub fn all(v: impl IntoDp) -> EdgeInsets {
        let v = v.into_dp();
        EdgeInsets::only(v, v, v, v)
    }

    /// `horizontal` on the left and right, `vertical` on the top and bottom.
    pub fn symmetric(horizontal: impl IntoDp, vertical: impl IntoDp) -> EdgeInsets {
        let (h, v) = (horizontal.into_dp(), vertical.into_dp());
        EdgeInsets::only(h, v, h, v)
    }

    /// Each side given explicitly (Flutter's `fromLTRB`).
    pub fn only(
        left: impl IntoDp,
        top: impl IntoDp,
        right: impl IntoDp,
        bottom: impl IntoDp,
    ) -> EdgeInsets {
        EdgeInsets {
            left: left.into_dp(),
            top: top.into_dp(),
            right: right.into_dp(),
            bottom: bottom.into_dp(),
        }
    }

    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }
}

/// A point within a box: `(-1, -1)` is the top left, `(0, 0)` the centre and
/// `(1, 1)` the bottom right. Values other than -1, 0 and 1 are rounded to
/// the nearest of the three (flexbox has no fractional alignment).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alignment {
    pub x: f32,
    pub y: f32,
}

impl Alignment {
    pub const TOP_LEFT: Alignment = Alignment::new(-1.0, -1.0);
    pub const TOP_CENTER: Alignment = Alignment::new(0.0, -1.0);
    pub const TOP_RIGHT: Alignment = Alignment::new(1.0, -1.0);
    pub const CENTER_LEFT: Alignment = Alignment::new(-1.0, 0.0);
    pub const CENTER: Alignment = Alignment::new(0.0, 0.0);
    pub const CENTER_RIGHT: Alignment = Alignment::new(1.0, 0.0);
    pub const BOTTOM_LEFT: Alignment = Alignment::new(-1.0, 1.0);
    pub const BOTTOM_CENTER: Alignment = Alignment::new(0.0, 1.0);
    pub const BOTTOM_RIGHT: Alignment = Alignment::new(1.0, 1.0);

    pub const fn new(x: f32, y: f32) -> Alignment {
        Alignment { x, y }
    }
}

impl Default for Alignment {
    fn default() -> Self {
        Alignment::CENTER
    }
}

/// How a `Row`/`Column` places its children along its main axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MainAxisAlignment {
    #[default]
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// How a `Row`/`Column` places its children across its main axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CrossAxisAlignment {
    Start,
    End,
    #[default]
    Center,
    /// Children fill the cross axis.
    Stretch,
    Baseline,
}

/// Whether a `Row`/`Column` takes all the space along its main axis
/// (`Max`, the default, when its parent allows it) or only what its
/// children need (`Min`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MainAxisSize {
    Min,
    #[default]
    Max,
}

/// Horizontal or vertical.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Minimum and maximum size of a box. `f32::INFINITY` means no maximum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxConstraints {
    pub min_width: f32,
    pub max_width: f32,
    pub min_height: f32,
    pub max_height: f32,
}

impl Default for BoxConstraints {
    fn default() -> Self {
        BoxConstraints::new(0.0, f32::INFINITY, 0.0, f32::INFINITY)
    }
}

impl BoxConstraints {
    pub fn new(
        min_width: impl IntoDp,
        max_width: impl IntoDp,
        min_height: impl IntoDp,
        max_height: impl IntoDp,
    ) -> BoxConstraints {
        BoxConstraints {
            min_width: min_width.into_dp(),
            max_width: max_width.into_dp(),
            min_height: min_height.into_dp(),
            max_height: max_height.into_dp(),
        }
    }

    /// Exactly `size`.
    pub fn tight(size: Size) -> BoxConstraints {
        BoxConstraints::new(size.width, size.width, size.height, size.height)
    }

    /// At most `size`.
    pub fn loose(size: Size) -> BoxConstraints {
        BoxConstraints::new(0.0, size.width, 0.0, size.height)
    }

    /// Only a minimum.
    pub fn min(width: impl IntoDp, height: impl IntoDp) -> BoxConstraints {
        BoxConstraints::new(width, f32::INFINITY, height, f32::INFINITY)
    }

    /// Only a maximum.
    pub fn max(width: impl IntoDp, height: impl IntoDp) -> BoxConstraints {
        BoxConstraints::new(0.0, width, 0.0, height)
    }
}

/// How the child of a `Flexible` fills the space it is given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlexFit {
    /// Exactly its share (`Expanded`).
    Tight,
    /// At most its share.
    #[default]
    Loose,
}

/// How a `Stack` sizes its non-positioned children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StackFit {
    /// They may be any size up to the stack's (default).
    #[default]
    Loose,
    /// They are exactly the stack's size.
    Expand,
    /// They get the stack's own constraints.
    Passthrough,
}

/// How a `Wrap` places children within a run, and runs within the wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WrapAlignment {
    #[default]
    Start,
    End,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// How a `Wrap` places children across a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WrapCrossAlignment {
    #[default]
    Start,
    End,
    Center,
}

/// Whether the window is taller than it is wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Orientation {
    Portrait,
    Landscape,
}

// ---------------------------------------------------------------------------
// Internal layout description of an element

/// The constraint a node receives along one axis, as in Flutter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Tight,
    Loose,
    Unbounded,
}

/// The constraints of a `LayoutBuilder` that took `size` in `modes`: it
/// fills the bounded axes, so its size there is the most it was allowed.
pub(crate) fn builder_constraints(modes: [Mode; 2], size: Size) -> BoxConstraints {
    let range = |mode, size| match mode {
        Mode::Tight => (size, size),
        Mode::Loose => (0.0, size),
        Mode::Unbounded => (0.0, f32::INFINITY),
    };
    let (min_width, max_width) = range(modes[0], size.width);
    let (min_height, max_height) = range(modes[1], size.height);
    BoxConstraints {
        min_width,
        max_width,
        min_height,
        max_height,
    }
}

impl Mode {
    fn loosen(self) -> Mode {
        match self {
            Mode::Tight | Mode::Loose => Mode::Loose,
            Mode::Unbounded => Mode::Unbounded,
        }
    }
}

/// How an element arranges its children.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum LayoutKind {
    /// At most one child (`Container`, `Padding`, `SizedBox`, ...). With an
    /// alignment the child is loosely constrained and placed by it;
    /// otherwise constraints pass through and the child sits at the top
    /// left.
    #[default]
    Box,
    Aligned(Alignment),
    /// A `FittedBox`: its child is laid out unconstrained, then drawn
    /// scaled and placed to fit (see `vdom`'s `fitted_transform`).
    Fitted {
        fit: BoxFit,
        alignment: Alignment,
    },
    Flex {
        axis: Axis,
        main: MainAxisAlignment,
        cross: CrossAxisAlignment,
        size: MainAxisSize,
        spacing: f32,
    },
    /// Children overlap; positioned ones are placed by their insets.
    Stack {
        alignment: Alignment,
        fit: StackFit,
    },
    Wrap {
        direction: Axis,
        alignment: WrapAlignment,
        spacing: f32,
        run_alignment: WrapAlignment,
        run_spacing: f32,
        cross: WrapCrossAlignment,
    },
    /// A `LayoutBuilder`: fills each bounded axis whatever its child's
    /// size, so its own size tells the constraints it was given. They pass
    /// through to the child.
    Builder,
    /// Sized by measuring its content (text, native controls).
    Leaf,
    /// A scroll view: expands along `axis`, where its children are
    /// unconstrained (and scroll); passes constraints through across it.
    Scroll {
        axis: Axis,
    },
}

/// Insets of a `Positioned` child of a `Stack`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Insets {
    pub left: Option<Dimension>,
    pub top: Option<Dimension>,
    pub right: Option<Dimension>,
    pub bottom: Option<Dimension>,
}

/// Everything about an element that affects layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LayoutSpec {
    pub kind: LayoutKind,
    pub width: Option<Dimension>,
    pub height: Option<Dimension>,
    pub constraints: BoxConstraints,
    /// Optional percentage/dp min sizes (overrides `constraints.min_*`).
    pub min_size: [Option<Dimension>; 2],
    /// Optional percentage/dp max sizes (overrides `constraints.max_*`).
    pub max_size: [Option<Dimension>; 2],
    pub padding: EdgeInsets,
    /// Border widths of a decoration: inset the children like padding.
    pub border: EdgeInsets,
    pub margin: EdgeInsets,
    /// Expands along `[x, y]` when its constraint is bounded.
    pub fill: [bool; 2],
    /// Set on `IntrinsicWidth` / `IntrinsicHeight`: the child is given no
    /// bound along `[x, y]`, so it takes its content's size there.
    pub intrinsic: [bool; 2],
    /// Set on `Expanded`/`Flexible`: how it flexes inside a `Row`/`Column`.
    pub flex: Option<(f32, FlexFit)>,
    pub aspect_ratio: Option<f32>,
    /// Set on `Positioned` (and a `View` with `position: Absolute`): taken
    /// out of the parent's flow and placed by these insets, in any parent.
    pub position: Option<Insets>,
    /// Overrides the parent `Row`/`Column`/`Wrap`'s cross-axis alignment
    /// for this child (React Native's `align_self`).
    pub align_self: Option<CrossAxisAlignment>,
    /// React Native's `flex_grow`/`flex_shrink`/`flex_basis`, in a
    /// `Row`/`Column` parent; replaces `flex`.
    pub flex_factors: Option<FlexFactors>,
}

/// How a child grows and shrinks along its flex parent's main axis (CSS
/// flexbox, as in React Native).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FlexFactors {
    pub grow: f32,
    pub shrink: f32,
    /// The size before growing or shrinking; `None` is its natural size.
    pub basis: Option<Dimension>,
}

impl LayoutSpec {
    pub(crate) fn new(kind: LayoutKind) -> LayoutSpec {
        LayoutSpec {
            kind,
            ..LayoutSpec::default()
        }
    }

    /// Whether children that expand along `axis` make this node expand too
    /// (Flutter passes their constraints through).
    pub(crate) fn passes_fill(&self, axis: usize) -> bool {
        match &self.kind {
            LayoutKind::Box => self.size(axis).is_none() && self.aspect_ratio.is_none(),
            LayoutKind::Flex { axis: a, .. } => cross_index(*a) == axis,
            LayoutKind::Stack { .. } => self.size(axis).is_none(),
            LayoutKind::Scroll { axis: a } => cross_index(*a) == axis,
            LayoutKind::Aligned(_)
            | LayoutKind::Builder
            | LayoutKind::Fitted { .. }
            | LayoutKind::Wrap { .. }
            | LayoutKind::Leaf => false,
        }
    }

    /// Whether this node itself expands along `axis` when its constraint
    /// there is loose (bounded).
    pub(crate) fn wants_fill(&self, axis: usize) -> bool {
        self.fill[axis]
            || match &self.kind {
                LayoutKind::Aligned(_) | LayoutKind::Builder => true,
                LayoutKind::Scroll { axis: a } => main_index(*a) == axis,
                LayoutKind::Flex {
                    axis: a,
                    size: MainAxisSize::Max,
                    ..
                } => main_index(*a) == axis,
                _ => false,
            }
    }

    pub(crate) fn size(&self, axis: usize) -> Option<Dimension> {
        [self.width, self.height][axis]
    }

    /// The constraint modes this node gives to its children.
    pub(crate) fn child_modes(&self, own: [Mode; 2], child: &LayoutSpec) -> [Mode; 2] {
        if let Some(p) = child.position {
            // Out of the flow: sized by its own size or two opposite insets.
            let w = child.width.is_some() || (p.left.is_some() && p.right.is_some());
            let h = child.height.is_some() || (p.top.is_some() && p.bottom.is_some());
            return [w, h].map(|tight| if tight { Mode::Tight } else { Mode::Unbounded });
        }
        // A size of its own makes the constraint on that axis tight (for a
        // percentage, only when the parent itself is bounded on that axis).
        let own = [0, 1].map(|a| match self.size(a) {
            Some(Dimension::Dp(_)) => Mode::Tight,
            Some(Dimension::Percent(_)) if own[a] != Mode::Unbounded => Mode::Tight,
            _ => own[a],
        });
        match &self.kind {
            LayoutKind::Box | LayoutKind::Leaf => {
                if self.aspect_ratio.is_some() {
                    return [Mode::Tight; 2];
                }
                // A box that expands (SizedBox.expand) makes its child fill
                // it; otherwise constraints pass through.
                [0, 1].map(|a| {
                    if self.intrinsic[a] {
                        Mode::Unbounded
                    } else if self.fill[a] && own[a] != Mode::Unbounded {
                        Mode::Tight
                    } else {
                        own[a]
                    }
                })
            }
            LayoutKind::Aligned(_) => own.map(Mode::loosen),
            LayoutKind::Builder => own,
            // Laid out at its natural size, then scaled to fit.
            LayoutKind::Fitted { .. } => [Mode::Unbounded; 2],
            LayoutKind::Flex { axis, cross, .. } => {
                let main = match (child.flex_factors, child.flex) {
                    (Some(f), _) if f.grow > 0.0 || f.basis.is_some() => Mode::Loose,
                    (Some(_), _) => Mode::Unbounded,
                    (None, Some((_, FlexFit::Tight))) => Mode::Tight,
                    (None, Some((_, FlexFit::Loose))) => Mode::Loose,
                    (None, None) => Mode::Unbounded,
                };
                let ci = cross_index(*axis);
                let cross = child.align_self.as_ref().unwrap_or(cross);
                let cross = match (cross, own[ci]) {
                    (_, Mode::Unbounded) => Mode::Unbounded,
                    (CrossAxisAlignment::Stretch, _) => Mode::Tight,
                    _ => Mode::Loose,
                };
                let mut m = [Mode::Unbounded; 2];
                m[main_index(*axis)] = main;
                m[ci] = cross;
                m
            }
            LayoutKind::Stack { fit, .. } => match fit {
                StackFit::Loose => own.map(Mode::loosen),
                StackFit::Expand => own.map(|m| match m {
                    Mode::Unbounded => Mode::Unbounded,
                    _ => Mode::Tight,
                }),
                StackFit::Passthrough => own,
            },
            LayoutKind::Wrap { direction, .. } => {
                let mut m = [Mode::Unbounded; 2];
                m[main_index(*direction)] = own[main_index(*direction)].loosen();
                m
            }
            LayoutKind::Scroll { axis } => {
                let mut m = own;
                m[main_index(*axis)] = Mode::Unbounded;
                m
            }
        }
    }

    /// The Taffy style for this node, given the modes it receives and its
    /// parent's layout (`None` for the root).
    ///
    /// `wants` is whether the node expands along each axis when loosely
    /// constrained: [`wants_fill`](Self::wants_fill), or a child's wish
    /// passed through.
    pub(crate) fn style(
        &self,
        modes: [Mode; 2],
        wants: [bool; 2],
        parent: Option<&LayoutSpec>,
    ) -> taffy::Style {
        use taffy::prelude::*;

        let mut s = Style {
            flex_shrink: 0.0,
            // Every node is the containing block of its positioned
            // children (Taffy otherwise resolves them against the root).
            position: Position::Relative,
            ..Style::default()
        };
        match &self.kind {
            LayoutKind::Box | LayoutKind::Builder | LayoutKind::Leaf => {
                s.display = Display::Flex;
                s.flex_direction = FlexDirection::Column;
                s.align_items = AlignItems::START;
                s.justify_content = JustifyContent::START;
            }
            LayoutKind::Fitted { .. } => {
                // A row, so the child's width is its main size: its natural
                // one (it doesn't shrink), where a column would fit it to
                // this box.
                s.display = Display::Flex;
                s.flex_direction = FlexDirection::Row;
                s.align_items = AlignItems::START;
                s.justify_content = JustifyContent::START;
            }
            LayoutKind::Aligned(a) => {
                s.display = Display::Flex;
                s.flex_direction = FlexDirection::Column;
                s.align_items = align_items(a.x);
                s.justify_content = justify(a.y);
            }
            LayoutKind::Flex {
                axis,
                main,
                cross,
                spacing,
                ..
            } => {
                s.display = Display::Flex;
                s.flex_direction = match axis {
                    Axis::Horizontal => FlexDirection::Row,
                    Axis::Vertical => FlexDirection::Column,
                };
                s.justify_content = match main {
                    MainAxisAlignment::Start => JustifyContent::START,
                    MainAxisAlignment::End => JustifyContent::END,
                    MainAxisAlignment::Center => JustifyContent::CENTER,
                    MainAxisAlignment::SpaceBetween => JustifyContent::SPACE_BETWEEN,
                    MainAxisAlignment::SpaceAround => JustifyContent::SPACE_AROUND,
                    MainAxisAlignment::SpaceEvenly => JustifyContent::SPACE_EVENLY,
                };
                s.align_items = match cross {
                    CrossAxisAlignment::Start => AlignItems::START,
                    CrossAxisAlignment::End => AlignItems::END,
                    CrossAxisAlignment::Center => AlignItems::CENTER,
                    CrossAxisAlignment::Stretch => AlignItems::STRETCH,
                    CrossAxisAlignment::Baseline => AlignItems::BASELINE,
                };
                s.gap = gap(*axis, *spacing, 0.0);
            }
            LayoutKind::Stack { alignment, .. } => {
                // One grid cell holds every child; an auto track stretches
                // to the stack's size, or fits its largest child.
                s.display = Display::Grid;
                s.justify_items = align_items(alignment.x);
                s.align_items = align_items(alignment.y);
            }
            LayoutKind::Scroll { axis } => {
                s.display = Display::Flex;
                s.flex_direction = match axis {
                    Axis::Horizontal => FlexDirection::Row,
                    Axis::Vertical => FlexDirection::Column,
                };
                s.align_items = AlignItems::START;
                s.justify_content = JustifyContent::START;
                // Content may exceed the box, which may shrink below it.
                let scroll = |a| {
                    if main_index(*axis) == a {
                        taffy::Overflow::Scroll
                    } else {
                        taffy::Overflow::Visible
                    }
                };
                s.overflow = taffy::Point {
                    x: scroll(0),
                    y: scroll(1),
                };
                s.scrollbar_width = 0.0;
            }
            LayoutKind::Wrap {
                direction,
                alignment,
                spacing,
                run_alignment,
                run_spacing,
                cross,
            } => {
                s.display = Display::Flex;
                s.flex_wrap = FlexWrap::Wrap;
                s.flex_direction = match direction {
                    Axis::Horizontal => FlexDirection::Row,
                    Axis::Vertical => FlexDirection::Column,
                };
                s.justify_content = wrap_alignment(*alignment);
                s.align_content = wrap_alignment(*run_alignment);
                s.align_items = match cross {
                    WrapCrossAlignment::Start => AlignItems::START,
                    WrapCrossAlignment::End => AlignItems::END,
                    WrapCrossAlignment::Center => AlignItems::CENTER,
                };
                s.gap = gap(*direction, *spacing, *run_spacing);
            }
        }

        s.size = Size {
            width: self
                .width
                .map_or(Dimension::auto(), self::Dimension::to_taffy),
            height: self
                .height
                .map_or(Dimension::auto(), self::Dimension::to_taffy),
        };
        let c = &self.constraints;
        s.min_size = Size {
            width: self.min_size[0]
                .map_or_else(|| length(c.min_width), self::Dimension::to_taffy_lpa),
            height: self.min_size[1]
                .map_or_else(|| length(c.min_height), self::Dimension::to_taffy_lpa),
        };
        s.max_size = Size {
            width: self.max_size[0].map_or_else(
                || max_length(c.max_width),
                self::Dimension::to_taffy_max_lpa,
            ),
            height: self.max_size[1].map_or_else(
                || max_length(c.max_height),
                self::Dimension::to_taffy_max_lpa,
            ),
        };
        if let LayoutKind::Fitted { .. } = self.kind {
            // Never wider or taller than a bounded parent: the child's
            // natural size is what gets scaled down, not the box.
            if modes[0] != Mode::Unbounded && self.max_size[0].is_none() {
                s.max_size.width = percent(1.0);
            }
            if modes[1] != Mode::Unbounded && self.max_size[1].is_none() {
                s.max_size.height = percent(1.0);
            }
        }
        s.padding = Rect {
            left: length(self.padding.left),
            right: length(self.padding.right),
            top: length(self.padding.top),
            bottom: length(self.padding.bottom),
        };
        s.border = Rect {
            left: length(self.border.left),
            right: length(self.border.right),
            top: length(self.border.top),
            bottom: length(self.border.bottom),
        };
        s.margin = Rect {
            left: length(self.margin.left),
            right: length(self.margin.right),
            top: length(self.margin.top),
            bottom: length(self.margin.bottom),
        };
        s.aspect_ratio = self.aspect_ratio;

        let fills = [0, 1].map(|a| {
            self.size(a).is_none()
                && match modes[a] {
                    Mode::Tight => true,
                    Mode::Loose => wants[a],
                    Mode::Unbounded => false,
                }
        });

        if let LayoutKind::Stack { .. } = &self.kind {
            // Along an axis where the stack's size is set (by its parent or
            // its own), its one track is exactly that size. An automatic
            // track would fit its children, and finding their min- and
            // max-content sizes measures every text below (a navigator's
            // whole screen) two more times per layout.
            let track = |a: usize| {
                if fills[a] || self.size(a).is_some() {
                    vec![minmax(length(0.0), fr(1.0))]
                } else {
                    Vec::new()
                }
            };
            s.grid_template_columns = track(0);
            s.grid_template_rows = track(1);
        }

        if let (Some(p), Some(_)) = (self.position, parent) {
            // Out of the parent's flow, at these insets from its padding
            // box (each node is a containing block: Taffy's default
            // position is relative).
            s.position = Position::Absolute;
            let inset = |v: Option<self::Dimension>| {
                v.map_or(LengthPercentageAuto::auto(), self::Dimension::to_taffy_lpa)
            };
            s.inset = Rect {
                left: inset(p.left),
                right: inset(p.right),
                top: inset(p.top),
                bottom: inset(p.bottom),
            };
            return s;
        }

        match parent.map(|p| &p.kind) {
            Some(LayoutKind::Flex { axis, .. }) => {
                let main = main_index(*axis);
                if let Some(f) = self.flex_factors {
                    s.flex_grow = f.grow;
                    s.flex_shrink = f.shrink;
                    s.flex_basis = f.basis.map_or(Dimension::auto(), self::Dimension::to_taffy);
                    if f.shrink > 0.0 {
                        set_min(&mut s, main, 0.0);
                    }
                } else if let Some((flex, fit)) = self.flex {
                    // Tight (Expanded), or loose with content that expands:
                    // take a `flex` share of the free space. Loose content
                    // that doesn't expand keeps its natural size, shrinking
                    // (and wrapping) only when there isn't room. Flexbox
                    // shrinks such children in proportion to their natural
                    // sizes, where Flutter caps each at its flex share.
                    if fit == FlexFit::Tight || wants[main] {
                        s.flex_grow = flex;
                        s.flex_shrink = 1.0;
                        s.flex_basis = length(0.0);
                    } else {
                        s.flex_shrink = flex;
                        s.flex_basis = Dimension::auto();
                    }
                    set_min(&mut s, main, 0.0);
                }
                if let Some(a) = self.align_self {
                    s.align_self = Some(cross_align(a));
                }
                if fills[1 - main] {
                    s.align_self = Some(AlignSelf::STRETCH);
                }
            }
            Some(LayoutKind::Wrap { direction, .. }) => {
                if let Some(a) = self.align_self {
                    s.align_self = Some(cross_align(a));
                }
                if fills[1 - main_index(*direction)] {
                    s.align_self = Some(AlignSelf::STRETCH);
                }
            }
            Some(LayoutKind::Scroll { axis }) => {
                if fills[cross_index(*axis)] {
                    s.align_self = Some(AlignSelf::STRETCH);
                }
            }
            Some(LayoutKind::Stack { .. }) => {
                s.grid_row = Line {
                    start: line(1),
                    end: GridPlacement::Auto,
                };
                s.grid_column = Line {
                    start: line(1),
                    end: GridPlacement::Auto,
                };
                if fills[0] {
                    s.justify_self = Some(AlignSelf::STRETCH);
                }
                if fills[1] {
                    s.align_self = Some(AlignSelf::STRETCH);
                }
            }
            // Single-child boxes (and the root) are vertical flex
            // containers: fill vertically by growing, horizontally by
            // stretching.
            _ => {
                if fills[1] {
                    s.flex_grow = 1.0;
                    s.flex_shrink = 1.0;
                    s.flex_basis = length(0.0);
                }
                if fills[0] {
                    s.align_self = Some(AlignSelf::STRETCH);
                }
            }
        }
        s
    }
}

/// The transform that draws a child of natural frame `content` (relative
/// to its parent) inside a box of size `outer`, scaled by `fit` and placed
/// by `alignment`. Transforms act around the view's centre. Identity when a
/// size is zero or not finite, which would give a `NaN` or infinite scale.
pub(crate) fn fitted_transform(
    fit: BoxFit,
    alignment: Alignment,
    outer: Size,
    content: Rect,
) -> ViewTransform {
    let (bw, bh, cw, ch) = (outer.width, outer.height, content.width, content.height);
    if ![bw, bh, cw, ch].iter().all(|v| v.is_finite() && *v > 0.0) {
        return ViewTransform::IDENTITY;
    }
    let (fx, fy) = (bw / cw, bh / ch);
    let (sx, sy) = match fit {
        BoxFit::Fill => (fx, fy),
        BoxFit::Contain => (fx.min(fy), fx.min(fy)),
        BoxFit::Cover => (fx.max(fy), fx.max(fy)),
        BoxFit::FitWidth => (fx, fx),
        BoxFit::FitHeight => (fy, fy),
        BoxFit::None => (1.0, 1.0),
        BoxFit::ScaleDown => (fx.min(fy).min(1.0), fx.min(fy).min(1.0)),
    };
    // Where the scaled child's top left lands, then how far its centre is
    // from the centre of its laid-out frame.
    let (sw, sh) = (cw * sx, ch * sy);
    let left = (bw - sw) * (alignment.x + 1.0) / 2.0;
    let top = (bh - sh) * (alignment.y + 1.0) / 2.0;
    ViewTransform::IDENTITY
        .translate(
            left + sw / 2.0 - content.x - cw / 2.0,
            top + sh / 2.0 - content.y - ch / 2.0,
        )
        .scale_x(sx)
        .scale_y(sy)
}

fn cross_align(a: CrossAxisAlignment) -> taffy::AlignSelf {
    match a {
        CrossAxisAlignment::Start => taffy::AlignSelf::START,
        CrossAxisAlignment::End => taffy::AlignSelf::END,
        CrossAxisAlignment::Center => taffy::AlignSelf::CENTER,
        CrossAxisAlignment::Stretch => taffy::AlignSelf::STRETCH,
        CrossAxisAlignment::Baseline => taffy::AlignSelf::BASELINE,
    }
}

fn gap(axis: Axis, main: f32, cross: f32) -> taffy::Size<taffy::LengthPercentage> {
    use taffy::prelude::*;
    match axis {
        Axis::Horizontal => Size {
            width: length(main),
            height: length(cross),
        },
        Axis::Vertical => Size {
            width: length(cross),
            height: length(main),
        },
    }
}

fn wrap_alignment(a: WrapAlignment) -> taffy::AlignContent {
    use taffy::AlignContent as C;
    match a {
        WrapAlignment::Start => C::START,
        WrapAlignment::End => C::END,
        WrapAlignment::Center => C::CENTER,
        WrapAlignment::SpaceBetween => C::SPACE_BETWEEN,
        WrapAlignment::SpaceAround => C::SPACE_AROUND,
        WrapAlignment::SpaceEvenly => C::SPACE_EVENLY,
    }
}

fn main_index(axis: Axis) -> usize {
    match axis {
        Axis::Horizontal => 0,
        Axis::Vertical => 1,
    }
}

fn cross_index(axis: Axis) -> usize {
    1 - main_index(axis)
}

fn set_min(s: &mut taffy::Style, axis: usize, v: f32) {
    use taffy::prelude::*;
    if axis == 0 {
        s.min_size.width = length(v);
    } else {
        s.min_size.height = length(v);
    }
}

fn max_length(v: f32) -> taffy::LengthPercentageAuto {
    if v.is_finite() {
        taffy::LengthPercentageAuto::length(v)
    } else {
        taffy::LengthPercentageAuto::auto()
    }
}

fn snap(v: f32) -> i8 {
    if v < -1.0 / 3.0 {
        -1
    } else if v > 1.0 / 3.0 {
        1
    } else {
        0
    }
}

fn align_items(x: f32) -> taffy::AlignItems {
    match snap(x) {
        -1 => taffy::AlignItems::START,
        0 => taffy::AlignItems::CENTER,
        _ => taffy::AlignItems::END,
    }
}

fn justify(y: f32) -> taffy::JustifyContent {
    match snap(y) {
        -1 => taffy::JustifyContent::START,
        0 => taffy::JustifyContent::CENTER,
        _ => taffy::JustifyContent::END,
    }
}

#[cfg(test)]
mod fitted_tests {
    use super::*;

    fn t(
        fit: BoxFit,
        alignment: Alignment,
        outer: (f32, f32),
        content: (f32, f32),
    ) -> ViewTransform {
        fitted_transform(
            fit,
            alignment,
            Size::new(outer.0, outer.1),
            Rect::new(0.0, 0.0, content.0, content.1),
        )
    }

    fn close(a: ViewTransform, b: ViewTransform) {
        let (a, b) = (a.values(), b.values());
        assert!(
            a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4),
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn each_fit_scales_a_200_by_100_child_into_100_by_100() {
        let c = Alignment::CENTER;
        // Contain scales it to 100 x 50; cover, height and none keep 200 x 100,
        // centred (50 off each side); fill squeezes it to 100 x 100.
        close(
            t(BoxFit::Contain, c, (100.0, 100.0), (200.0, 100.0)),
            ViewTransform::new().translate(-50.0, 0.0).scale(0.5),
        );
        close(
            t(BoxFit::Cover, c, (100.0, 100.0), (200.0, 100.0)),
            ViewTransform::new().translate(-50.0, 0.0),
        );
        close(
            t(BoxFit::Fill, c, (100.0, 100.0), (200.0, 100.0)),
            ViewTransform::new().translate(-50.0, 0.0).scale_x(0.5),
        );
        close(
            t(BoxFit::FitWidth, c, (100.0, 100.0), (200.0, 100.0)),
            ViewTransform::new().translate(-50.0, 0.0).scale(0.5),
        );
        close(
            t(BoxFit::FitHeight, c, (100.0, 100.0), (200.0, 100.0)),
            ViewTransform::new().translate(-50.0, 0.0),
        );
        close(
            t(BoxFit::None, c, (100.0, 100.0), (200.0, 100.0)),
            ViewTransform::new().translate(-50.0, 0.0),
        );
    }

    #[test]
    fn scale_down_never_enlarges() {
        close(
            t(
                BoxFit::ScaleDown,
                Alignment::TOP_LEFT,
                (400.0, 400.0),
                (100.0, 50.0),
            ),
            ViewTransform::new().translate(0.0, 0.0),
        );
        close(
            t(
                BoxFit::Contain,
                Alignment::TOP_LEFT,
                (400.0, 400.0),
                (100.0, 50.0),
            ),
            ViewTransform::new().translate(150.0, 75.0).scale(4.0),
        );
    }

    #[test]
    fn alignment_places_the_scaled_child() {
        // A 50 x 50 child at its own size in a 100 x 100 box.
        let s = |a| t(BoxFit::None, a, (100.0, 100.0), (50.0, 50.0));
        close(
            s(Alignment::BOTTOM_RIGHT),
            ViewTransform::new().translate(50.0, 50.0),
        );
        close(s(Alignment::TOP_LEFT), ViewTransform::IDENTITY);
    }

    #[test]
    fn empty_or_unbounded_sizes_give_no_transform() {
        for (outer, content) in [
            ((100.0, 100.0), (0.0, 20.0)),
            ((0.0, 100.0), (50.0, 20.0)),
            ((f32::INFINITY, 100.0), (50.0, 20.0)),
            ((100.0, 100.0), (f32::NAN, 20.0)),
        ] {
            close(
                t(BoxFit::Contain, Alignment::CENTER, outer, content),
                ViewTransform::IDENTITY,
            );
        }
    }
}
