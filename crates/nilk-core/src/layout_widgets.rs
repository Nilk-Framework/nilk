//! Layout widgets with Flutter's names. Most have no native view: they only
//! position their children (`Opacity`, `ClipRRect` are native views).

use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::backend::{EventKind, NodeKind};
use crate::decoration::{BoxDecoration, Gradient, Offset};
use crate::hooks::{use_safe_area, use_signal};
use crate::interactive::BoxFit;
use crate::layout::{
    Alignment, Axis, BoxConstraints, EdgeInsets, FlexFit, Insets, IntoDimension, IntoDp,
    LayoutKind, StackFit, WrapAlignment, WrapCrossAlignment,
};
use crate::style::{BorderRadius, ClipShape, ColorFilter, ShapePath, StyleProp, ViewTransform};
use crate::widget::{
    Event, EventHandler, Properties, VElement, Widget, collect_children, component, element,
    key_string,
};

/// Typestate: a required argument has been set.
#[doc(hidden)]
pub struct Set;
/// Typestate: a required argument has not been set yet.
#[doc(hidden)]
pub struct Unset;

/// `Into<Widget>` and `.key()` for a builder wrapping a `VElement`.
macro_rules! element_widget {
    ($ty:ident) => {
        impl From<$ty> for Widget {
            fn from(w: $ty) -> Widget {
                Widget::Element(Box::new(w.0))
            }
        }

        impl $ty {
            /// Key for list diffing.
            pub fn key(mut self, key: impl fmt::Display) -> Self {
                self.0.key = key_string(key);
                self
            }
        }
    };
}

/// `.child()` for a single-child builder.
macro_rules! child_setter {
    ($ty:ident) => {
        impl $ty {
            pub fn child(mut self, child: impl Into<Widget>) -> Self {
                self.0.children = vec![child.into()];
                self
            }
        }
    };
}

/// `.child()`, `.key()` and `Into<Widget>` (once the required argument is
/// set) for a typestate builder `$ty<P>`. `$marker` turns a missing
/// argument into a readable error (`on_unimplemented` needs literals).
macro_rules! typestate_widget {
    ($ty:ident, $marker:ident, $message:literal, $label:literal) => {
        #[doc(hidden)]
        #[diagnostic::on_unimplemented(message = $message, label = $label)]
        pub trait $marker {}
        impl $marker for Set {}

        impl<P> $ty<P> {
            pub fn child(mut self, child: impl Into<Widget>) -> Self {
                self.0.children = vec![child.into()];
                self
            }

            /// Key for list diffing.
            pub fn key(mut self, key: impl fmt::Display) -> Self {
                self.0.key = key_string(key);
                self
            }

            fn set(self) -> $ty<Set> {
                $ty(self.0, PhantomData)
            }
        }

        impl<P: $marker> From<$ty<P>> for Widget {
            fn from(w: $ty<P>) -> Widget {
                Widget::Element(Box::new(w.0))
            }
        }
    };
}

pub(crate) use {child_setter, element_widget};

/// Insets its child by `padding`.
///
/// `Padding::new().padding(EdgeInsets::all(8)).child(..)`
pub struct Padding<P = Unset>(VElement, PhantomData<P>);

impl Padding<Unset> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Padding(element("Padding", None, LayoutKind::Box), PhantomData)
    }
}

impl<P> Padding<P> {
    /// Space around the child (required).
    pub fn padding(mut self, padding: EdgeInsets) -> Padding<Set> {
        self.0.layout.padding = padding;
        self.set()
    }
}

typestate_widget!(
    Padding,
    PaddingRequired,
    "missing required argument `padding` for `Padding`",
    "add `padding: ...` (ui!) or `.padding(...)` (builder)"
);

/// Centres its child, taking all the space its parent allows.
///
/// `Center::new().child(..)`
pub struct Center(VElement);

impl Center {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Center(element(
            "Center",
            None,
            LayoutKind::Aligned(Alignment::CENTER),
        ))
    }
}

child_setter!(Center);
element_widget!(Center);

/// Places its child at `alignment`, taking all the space its parent
/// allows.
///
/// `Align::new().alignment(Alignment::BOTTOM_RIGHT).child(..)`
pub struct Align(VElement);

impl Align {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Align(element(
            "Align",
            None,
            LayoutKind::Aligned(Alignment::CENTER),
        ))
    }

    /// Where to put the child (default `Alignment::CENTER`).
    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.0.layout.kind = LayoutKind::Aligned(alignment);
        self
    }
}

child_setter!(Align);
element_widget!(Align);

/// A box of a fixed size; its child is made exactly that size.
///
/// `SizedBox::new().width(100).height(40)`, `SizedBox::shrink()`,
/// `SizedBox::expand()`
pub struct SizedBox(VElement);

impl SizedBox {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        SizedBox(element("SizedBox", None, LayoutKind::Box))
    }

    /// 0 x 0.
    pub fn shrink() -> Self {
        SizedBox::new().width(0).height(0)
    }

    /// As big as its parent allows.
    pub fn expand() -> Self {
        let mut b = SizedBox::new();
        b.0.layout.fill = [true, true];
        b
    }

    pub fn width(mut self, width: impl IntoDimension) -> Self {
        self.0.layout.width = Some(width.into_dimension());
        self
    }

    pub fn height(mut self, height: impl IntoDimension) -> Self {
        self.0.layout.height = Some(height.into_dimension());
        self
    }
}

child_setter!(SizedBox);
element_widget!(SizedBox);

/// Sizes its child to its content's height, as Flutter's `IntrinsicHeight`:
/// the child gets no height bound, so a `Row` with
/// `CrossAxisAlignment::Stretch` is as tall as its tallest child and
/// stretches the others to match (an accent bar beside wrapping text),
/// where a bounded parent would stretch them to its whole height.
///
/// The child is laid out once, at the width it is given: there is no
/// extra measuring pass. This box itself still fills a tight height.
///
/// `IntrinsicHeight::new().child(Row::new()..)`
pub struct IntrinsicHeight(VElement);

impl IntrinsicHeight {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("IntrinsicHeight", None, LayoutKind::Box);
        e.layout.intrinsic = [false, true];
        IntrinsicHeight(e)
    }
}

child_setter!(IntrinsicHeight);
element_widget!(IntrinsicHeight);

/// Sizes its child to its content's width, as Flutter's `IntrinsicWidth`:
/// the child gets no width bound, so a `Column` with
/// `CrossAxisAlignment::Stretch` is as wide as its widest child and
/// stretches the others to match (buttons of one width, no wider than the
/// widest), where a bounded parent would stretch them to its whole width.
///
/// Text in the child does not wrap, since it has no width to wrap at.
///
/// `IntrinsicWidth::new().child(Column::new()..)`
pub struct IntrinsicWidth(VElement);

impl IntrinsicWidth {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("IntrinsicWidth", None, LayoutKind::Box);
        e.layout.intrinsic = [true, false];
        IntrinsicWidth(e)
    }
}

child_setter!(IntrinsicWidth);
element_widget!(IntrinsicWidth);

fn flexible(tag: &'static str, fit: FlexFit) -> VElement {
    let mut e = element(tag, None, LayoutKind::Box);
    e.layout.flex = Some((1.0, fit));
    e
}

fn set_flex(e: &mut VElement, flex: f32) {
    if let Some((f, _)) = &mut e.layout.flex {
        *f = flex;
    }
}

/// Makes its child fill its share of a `Row`/`Column`'s free space.
///
/// `Expanded::new().flex(2).child(..)`
pub struct Expanded(VElement);

impl Expanded {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Expanded(flexible("Expanded", FlexFit::Tight))
    }

    /// Share of the free space, relative to other flexible children
    /// (default 1).
    pub fn flex(mut self, flex: impl IntoDp) -> Self {
        set_flex(&mut self.0, flex.into_dp());
        self
    }
}

child_setter!(Expanded);
element_widget!(Expanded);

/// Lets its child take up to its share of a `Row`/`Column`'s free space.
///
/// `Flexible::new().child(..)`; `.fit(FlexFit::Tight)` is `Expanded`.
pub struct Flexible(VElement);

impl Flexible {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Flexible(flexible("Flexible", FlexFit::Loose))
    }

    /// Share of the free space (default 1).
    pub fn flex(mut self, flex: impl IntoDp) -> Self {
        set_flex(&mut self.0, flex.into_dp());
        self
    }

    /// `Loose` (default): at most its share. `Tight`: exactly.
    pub fn fit(mut self, fit: FlexFit) -> Self {
        if let Some((_, f)) = &mut self.0.layout.flex {
            *f = fit;
        }
        self
    }
}

child_setter!(Flexible);
element_widget!(Flexible);

/// Empty space that takes its share of a `Row`/`Column`'s free space.
///
/// `Spacer::new()`, `Spacer::new().flex(2)`
pub struct Spacer(VElement);

impl Spacer {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Spacer(flexible("Spacer", FlexFit::Tight))
    }

    /// Share of the free space (default 1).
    pub fn flex(mut self, flex: impl IntoDp) -> Self {
        set_flex(&mut self.0, flex.into_dp());
        self
    }
}

element_widget!(Spacer);

/// Overlaps its children, in order (the last on top). Non-positioned
/// children are placed by `alignment`; wrap a child in [`Positioned`] to
/// place it by insets. The stack is as big as its largest non-positioned
/// child.
///
/// `Stack::new().children(widgets![background, Positioned::new().top(8).right(8).child(badge)])`
pub struct Stack(VElement);

impl Stack {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Stack(element(
            "Stack",
            None,
            LayoutKind::Stack {
                alignment: Alignment::TOP_LEFT,
                fit: StackFit::Loose,
            },
        ))
    }

    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Widget>,
    {
        self.0.children = collect_children(children);
        self
    }

    /// Where non-positioned children go (default `Alignment::TOP_LEFT`).
    pub fn alignment(mut self, value: Alignment) -> Self {
        if let LayoutKind::Stack { alignment, .. } = &mut self.0.layout.kind {
            *alignment = value;
        }
        self
    }

    /// How non-positioned children are sized (default `StackFit::Loose`).
    pub fn fit(mut self, value: StackFit) -> Self {
        if let LayoutKind::Stack { fit, .. } = &mut self.0.layout.kind {
            *fit = value;
        }
        self
    }
}

element_widget!(Stack);

/// Places its child in a [`Stack`] by distances from the stack's edges.
/// Giving both `left` and `right` (or `width`) fixes the child's width;
/// likewise vertically.
///
/// `Positioned::new().left(0).right(0).bottom(16).child(..)`
pub struct Positioned(VElement);

impl Positioned {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("Positioned", None, LayoutKind::Box);
        e.layout.position = Some(Insets::default());
        Positioned(e)
    }

    /// Covers the whole stack.
    pub fn fill() -> Self {
        Positioned::new().left(0).top(0).right(0).bottom(0)
    }

    fn insets(&mut self) -> &mut Insets {
        self.0.layout.position.get_or_insert_default()
    }

    pub fn left(mut self, v: impl IntoDimension) -> Self {
        self.insets().left = Some(v.into_dimension());
        self
    }

    pub fn top(mut self, v: impl IntoDimension) -> Self {
        self.insets().top = Some(v.into_dimension());
        self
    }

    pub fn right(mut self, v: impl IntoDimension) -> Self {
        self.insets().right = Some(v.into_dimension());
        self
    }

    pub fn bottom(mut self, v: impl IntoDimension) -> Self {
        self.insets().bottom = Some(v.into_dimension());
        self
    }

    pub fn width(mut self, v: impl IntoDimension) -> Self {
        self.0.layout.width = Some(v.into_dimension());
        self
    }

    pub fn height(mut self, v: impl IntoDimension) -> Self {
        self.0.layout.height = Some(v.into_dimension());
        self
    }
}

child_setter!(Positioned);
element_widget!(Positioned);

/// Lays out its children in runs, starting a new run when one is full.
///
/// `Wrap::new().spacing(8).run_spacing(8).children(chips)`
pub struct Wrap(VElement);

impl Wrap {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Wrap(element(
            "Wrap",
            None,
            LayoutKind::Wrap {
                direction: Axis::Horizontal,
                alignment: WrapAlignment::Start,
                spacing: 0.0,
                run_alignment: WrapAlignment::Start,
                run_spacing: 0.0,
                cross: WrapCrossAlignment::Start,
            },
        ))
    }

    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Widget>,
    {
        self.0.children = collect_children(children);
        self
    }

    fn kind(&mut self) -> &mut LayoutKind {
        &mut self.0.layout.kind
    }

    /// Direction of the runs (default `Axis::Horizontal`).
    pub fn direction(mut self, value: Axis) -> Self {
        if let LayoutKind::Wrap { direction, .. } = self.kind() {
            *direction = value;
        }
        self
    }

    /// Placement within a run.
    pub fn alignment(mut self, value: WrapAlignment) -> Self {
        if let LayoutKind::Wrap { alignment, .. } = self.kind() {
            *alignment = value;
        }
        self
    }

    /// Space between children in a run.
    pub fn spacing(mut self, value: impl IntoDp) -> Self {
        if let LayoutKind::Wrap { spacing, .. } = self.kind() {
            *spacing = value.into_dp();
        }
        self
    }

    /// Placement of the runs.
    pub fn run_alignment(mut self, value: WrapAlignment) -> Self {
        if let LayoutKind::Wrap { run_alignment, .. } = self.kind() {
            *run_alignment = value;
        }
        self
    }

    /// Space between runs.
    pub fn run_spacing(mut self, value: impl IntoDp) -> Self {
        if let LayoutKind::Wrap { run_spacing, .. } = self.kind() {
            *run_spacing = value.into_dp();
        }
        self
    }

    /// Placement of children across a run.
    pub fn cross_axis_alignment(mut self, value: WrapCrossAlignment) -> Self {
        if let LayoutKind::Wrap { cross, .. } = self.kind() {
            *cross = value;
        }
        self
    }
}

element_widget!(Wrap);

/// Sizes its child to a width / height ratio, as wide as allowed.
///
/// `AspectRatio::new().aspect_ratio(16.0 / 9.0).child(..)`
pub struct AspectRatio<P = Unset>(VElement, PhantomData<P>);

impl AspectRatio<Unset> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("AspectRatio", None, LayoutKind::Box);
        e.layout.fill = [true, false];
        AspectRatio(e, PhantomData)
    }
}

impl<P> AspectRatio<P> {
    /// Width divided by height (required).
    pub fn aspect_ratio(mut self, ratio: impl IntoDp) -> AspectRatio<Set> {
        self.0.layout.aspect_ratio = Some(ratio.into_dp());
        self.set()
    }
}

typestate_widget!(
    AspectRatio,
    AspectRatioRequired,
    "missing required argument `aspect_ratio` for `AspectRatio`",
    "add `aspect_ratio: ...` (ui!) or `.aspect_ratio(...)` (builder)"
);

/// Draws its child partially transparent (a native view with alpha).
///
/// `Opacity::new().opacity(0.5).child(..)`
pub struct Opacity<P = Unset>(VElement, PhantomData<P>);

impl Opacity<Unset> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Opacity(
            element("Opacity", Some(NodeKind::View), LayoutKind::Box),
            PhantomData,
        )
    }
}

impl<P> Opacity<P> {
    /// 0.0 (invisible) to 1.0 (opaque); required.
    pub fn opacity(mut self, opacity: f32) -> Opacity<Set> {
        self.0
            .set_style(StyleProp::Opacity(opacity.clamp(0.0, 1.0)));
        self.set()
    }
}

typestate_widget!(
    Opacity,
    OpacityRequired,
    "missing required argument `opacity` for `Opacity`",
    "add `opacity: ...` (ui!) or `.opacity(...)` (builder)"
);

/// Draws its child moved, scaled or rotated around its centre (a native
/// view with a transform). Layout ignores it: the child keeps its place
/// and siblings don't move. Angles are in degrees (Flutter's
/// `Transform.rotate` takes radians).
///
/// `Transform::new().rotate(15).scale(1.1).child(..)`
pub struct Transform {
    element: VElement,
    transform: ViewTransform,
}

impl Transform {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Transform {
            element: element("Transform", Some(NodeKind::View), LayoutKind::Box),
            transform: ViewTransform::IDENTITY,
        }
    }

    /// The whole transform at once.
    pub fn transform(mut self, transform: ViewTransform) -> Self {
        self.transform = transform;
        self
    }

    /// Moves it, in logical pixels.
    pub fn translate(mut self, offset: Offset) -> Self {
        self.transform = self.transform.translate(offset.dx, offset.dy);
        self
    }

    pub fn scale(mut self, scale: f32) -> Self {
        self.transform = self.transform.scale(scale);
        self
    }

    /// Clockwise, in degrees.
    pub fn rotate(mut self, degrees: impl IntoDp) -> Self {
        self.transform = self.transform.rotate(degrees);
        self
    }

    /// Drawing order among its siblings: higher on top (default 0).
    pub fn z_index(mut self, z: i32) -> Self {
        self.element.set_style(StyleProp::ZIndex(z));
        self
    }

    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.element.children = vec![child.into()];
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.element.key = Some(key.to_string());
        self
    }
}

impl From<Transform> for Widget {
    fn from(t: Transform) -> Widget {
        let mut e = t.element;
        if !t.transform.is_identity() {
            e.set_style(StyleProp::Transform(t.transform));
        }
        Widget::Element(Box::new(e))
    }
}

/// Scales and places its child to fit inside itself, as Flutter's
/// `FittedBox`. The child is laid out at its natural size (unconstrained),
/// then drawn scaled by `fit` and placed by `alignment`: a price label
/// shrinks instead of wrapping or overflowing.
///
/// `fit` is [`BoxFit::ScaleDown`] by default (never enlarges); `alignment`
/// is [`Alignment::CENTER`]. The box takes the child's natural size within
/// its constraints, so when it shrinks the child its height stays the
/// child's natural height unless the parent sets one (a `SizedBox`).
/// `clip(true)` hides what falls outside the box (`BoxFit::Cover`).
///
/// `FittedBox::new().fit(BoxFit::ScaleDown).child(..)`
pub struct FittedBox {
    element: VElement,
    fit: BoxFit,
    alignment: Alignment,
    child: Option<Widget>,
}

impl FittedBox {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        FittedBox {
            element: element("FittedBox", Some(NodeKind::View), LayoutKind::Box),
            fit: BoxFit::ScaleDown,
            alignment: Alignment::CENTER,
            child: None,
        }
    }

    pub fn fit(mut self, fit: BoxFit) -> Self {
        self.fit = fit;
        self
    }

    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Hides what is drawn outside the box (default `false`).
    pub fn clip(mut self, clip: bool) -> Self {
        self.element
            .set_style(StyleProp::Clip(clip.then_some(BorderRadius::ZERO)));
        self
    }

    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.child = Some(child.into());
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.element.key = key_string(key);
        self
    }
}

impl From<FittedBox> for Widget {
    fn from(f: FittedBox) -> Widget {
        let mut outer = f.element;
        outer.layout.kind = LayoutKind::Fitted {
            fit: f.fit,
            alignment: f.alignment,
        };
        // The scaled view: always a native view, since the transform that
        // fits it is set after layout.
        let mut content = element("FittedBoxContent", Some(NodeKind::View), LayoutKind::Box);
        content.attach = Some(std::rc::Rc::new(|_| {}));
        content.children = f.child.into_iter().collect();
        outer.children = vec![Widget::Element(Box::new(content))];
        Widget::Element(Box::new(outer))
    }
}

/// Builds its child from the space its parent gives it, as Flutter's
/// `LayoutBuilder`: the builder gets the [`BoxConstraints`], so a component
/// can adapt to the pane it is in rather than to the whole window
/// (`use_window`).
///
/// ```ignore
/// LayoutBuilder::new().builder(|c| if c.max_width > 400.0 { wide() } else { narrow() })
/// ```
///
/// It fills each axis on which its parent bounds it. Where there is no
/// bound (the height, in a `Column` or a scroll view) the maximum is
/// `f32::INFINITY` and it is as large as its child.
///
/// The builder runs again when the constraints change, when a signal it
/// read changes and when the parent renders again. The first build is part
/// of the same update as the layout that measured the space, so nothing is
/// drawn without it.
pub struct LayoutBuilder {
    build: BuildFn,
    key: Option<String>,
}

type BuildFn = Rc<dyn Fn(BoxConstraints) -> Widget>;

impl LayoutBuilder {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        LayoutBuilder {
            build: Rc::new(|_| Widget::Empty),
            key: None,
        }
    }

    pub fn builder<W: Into<Widget>>(mut self, f: impl Fn(BoxConstraints) -> W + 'static) -> Self {
        self.build = Rc::new(move |c| f(c).into());
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

impl From<LayoutBuilder> for Widget {
    fn from(l: LayoutBuilder) -> Widget {
        component(render_layout_builder, LayoutBuilderProps(l.build)).set_key(l.key)
    }
}

#[derive(Clone)]
struct LayoutBuilderProps(BuildFn);

impl Properties for LayoutBuilderProps {
    fn memo_eq(&self, _: &Self) -> bool {
        // Builder closures never compare equal.
        false
    }
}

#[derive(Clone)]
struct BuiltProps(BuildFn, BoxConstraints);

impl Properties for BuiltProps {
    fn memo_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) && self.1 == other.1
    }
}

fn render_layout_builder(LayoutBuilderProps(build): LayoutBuilderProps) -> Widget {
    let constraints = use_signal(|| None);
    let mut e = element("LayoutBuilder", None, LayoutKind::Builder);
    e.on(
        EventKind::Layout,
        Some(EventHandler::new(move |c: BoxConstraints| {
            if constraints.peek() != Some(c) {
                constraints.set(Some(c));
            }
        })),
        |event| match event {
            Event::Constraints(c) => Some(*c),
            _ => None,
        },
    );
    // A component of its own, so hooks in the builder start with its first
    // build, once the constraints are known.
    if let Some(c) = constraints.get() {
        e.children = vec![component(
            |BuiltProps(build, c)| build(c),
            BuiltProps(build, c),
        )];
    }
    Widget::Element(Box::new(e))
}

/// Paints a decoration behind its child; the border insets the child.
///
/// `DecoratedBox::new().decoration(BoxDecoration::new().color(..)).child(..)`
pub struct DecoratedBox<P = Unset>(VElement, PhantomData<P>);

impl DecoratedBox<Unset> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        DecoratedBox(
            element("DecoratedBox", Some(NodeKind::View), LayoutKind::Box),
            PhantomData,
        )
    }
}

impl<P> DecoratedBox<P> {
    /// What to paint; required.
    pub fn decoration(mut self, decoration: BoxDecoration) -> DecoratedBox<Set> {
        self.0.layout.border = decoration.padding();
        self.0.set_style(StyleProp::Decoration(decoration));
        self.set()
    }
}

typestate_widget!(
    DecoratedBox,
    DecoratedBoxRequired,
    "missing required argument `decoration` for `DecoratedBox`",
    "add `decoration: ...` (ui!) or `.decoration(...)` (builder)"
);

/// Clips its child to a rounded rectangle (a native view that clips).
///
/// `ClipRRect::new().border_radius(BorderRadius::circular(12)).child(..)`
pub struct ClipRRect(VElement);

impl ClipRRect {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("ClipRRect", Some(NodeKind::View), LayoutKind::Box);
        e.set_style(StyleProp::Clip(Some(BorderRadius::ZERO)));
        ClipRRect(e)
    }

    /// Corner radii (default square corners).
    pub fn border_radius(mut self, radius: BorderRadius) -> Self {
        self.0.set_style(StyleProp::Clip(Some(radius)));
        self
    }
}

child_setter!(ClipRRect);
element_widget!(ClipRRect);

/// Clips its child to the ellipse filling its box (a circle when square).
pub struct ClipOval(VElement);

impl ClipOval {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("ClipOval", Some(NodeKind::View), LayoutKind::Box);
        e.set_style(StyleProp::ClipShape(Some(ClipShape::Oval)));
        ClipOval(e)
    }
}

child_setter!(ClipOval);
element_widget!(ClipOval);

/// Clips its child to a [`ShapePath`], given in fractions of its box
/// (`.path(..)`); without one, to the box. Edges are smooth on Android 13
/// and later, and on iOS; older Android versions clip without
/// anti-aliasing.
pub struct ClipPath(VElement);

impl ClipPath {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("ClipPath", Some(NodeKind::View), LayoutKind::Box);
        e.set_style(StyleProp::ClipShape(Some(
            ClipShape::Path(ShapePath::new()),
        )));
        ClipPath(e)
    }

    pub fn path(mut self, path: ShapePath) -> Self {
        self.0
            .set_style(StyleProp::ClipShape(Some(ClipShape::Path(path))));
        self
    }
}

child_setter!(ClipPath);
element_widget!(ClipPath);

/// Shows its child only where a gradient is opaque: a fade at an edge, say
/// (Flutter's `ShaderMask` with `BlendMode.dstIn`).
///
/// `ShaderMask::new().gradient(LinearGradient::new([Colors::BLACK, Colors::TRANSPARENT]))`
pub struct ShaderMask(VElement);

impl ShaderMask {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        ShaderMask(element("ShaderMask", Some(NodeKind::View), LayoutKind::Box))
    }

    pub fn gradient(mut self, gradient: impl Into<Gradient>) -> Self {
        self.0
            .set_style(StyleProp::ShaderMask(Some(gradient.into())));
        self
    }
}

child_setter!(ShaderMask);
element_widget!(ShaderMask);

/// Changes the colors of its child: `ColorFilter::grayscale()`, or a color
/// blended over it. Android only for now: iOS draws the child unchanged.
pub struct ColorFiltered(VElement);

impl ColorFiltered {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        ColorFiltered(element(
            "ColorFiltered",
            Some(NodeKind::View),
            LayoutKind::Box,
        ))
    }

    pub fn color_filter(mut self, filter: ColorFilter) -> Self {
        self.0.set_style(StyleProp::ColorFilter(Some(filter)));
        self
    }
}

child_setter!(ColorFiltered);
element_widget!(ColorFiltered);

/// Insets its child so it is not covered by system UI (status bar, notch,
/// home indicator, navigation bar). Re-lays out when the insets change,
/// e.g. on rotation.
///
/// `SafeArea::new().child(..)`; `.top(false)` to ignore the top inset.
pub struct SafeArea {
    props: SafeAreaProps,
    key: Option<String>,
}

#[doc(hidden)]
#[derive(Clone)]
pub struct SafeAreaProps {
    child: Widget,
    sides: [bool; 4],
    minimum: EdgeInsets,
}

impl Properties for SafeAreaProps {
    fn memo_eq(&self, _: &Self) -> bool {
        // It holds a `Widget`, which never compares equal.
        false
    }
}

impl SafeArea {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        SafeArea {
            props: SafeAreaProps {
                child: Widget::Empty,
                sides: [true; 4],
                minimum: EdgeInsets::ZERO,
            },
            key: None,
        }
    }

    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.props.child = child.into();
        self
    }

    /// Whether to avoid the left inset (default `true`).
    pub fn left(mut self, avoid: bool) -> Self {
        self.props.sides[0] = avoid;
        self
    }

    /// Whether to avoid the top inset (default `true`).
    pub fn top(mut self, avoid: bool) -> Self {
        self.props.sides[1] = avoid;
        self
    }

    /// Whether to avoid the right inset (default `true`).
    pub fn right(mut self, avoid: bool) -> Self {
        self.props.sides[2] = avoid;
        self
    }

    /// Whether to avoid the bottom inset (default `true`).
    pub fn bottom(mut self, avoid: bool) -> Self {
        self.props.sides[3] = avoid;
        self
    }

    /// Padding to apply at least, insets or not.
    pub fn minimum(mut self, minimum: EdgeInsets) -> Self {
        self.props.minimum = minimum;
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

fn render_safe_area(p: SafeAreaProps) -> Widget {
    let insets = use_safe_area();
    let [l, t, r, b] = p.sides;
    let side = |avoid: bool, inset: f32, min: f32| if avoid { inset.max(min) } else { min };
    let padding = EdgeInsets {
        left: side(l, insets.left, p.minimum.left),
        top: side(t, insets.top, p.minimum.top),
        right: side(r, insets.right, p.minimum.right),
        bottom: side(b, insets.bottom, p.minimum.bottom),
    };
    Padding::new().padding(padding).child(p.child).into()
}

impl From<SafeArea> for Widget {
    fn from(s: SafeArea) -> Widget {
        component(render_safe_area, s.props).set_key(s.key)
    }
}
