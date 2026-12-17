//! The widget tree: what components return, built with builders or `ui!`.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::backend::{EventKind, NodeId, NodeKind, PropValue};
use crate::decoration::BoxDecoration;
use crate::decoration::Offset;
use crate::layout::{
    Alignment, Axis, BoxConstraints, CrossAxisAlignment, EdgeInsets, IntoDp, LayoutKind,
    LayoutSpec, MainAxisAlignment, MainAxisSize, Rect, Size,
};
use crate::reactive::ScopeId;
use crate::style::{Color, StyleProp};
use crate::text::{TextAlign, TextLayout, TextOverflow, TextSpan, TextWidthBasis};

/// A press on a button. Carries no data yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PressEvent;

/// A tap, double tap or long press, where it happened in the widget.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TapEvent {
    pub local_position: Offset,
}

/// A step of a drag (pan) gesture, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DragEvent {
    /// Where the pointer is in the widget.
    pub local_position: Offset,
    /// Movement since the previous update (zero for start and end).
    pub delta: Offset,
    /// Pointer velocity in logical pixels per second (set on end).
    pub velocity: Offset,
}

/// A scroll view's position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollEvent {
    /// How far the content is scrolled, from 0 to `max_scroll_extent`.
    pub offset: f32,
    pub max_scroll_extent: f32,
}

/// An event reported by the native side (or, for `Layout`, by the core).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Event {
    Press(PressEvent),
    Tap(TapEvent),
    DoubleTap(TapEvent),
    LongPress(TapEvent),
    PanStart(DragEvent),
    PanUpdate(DragEvent),
    PanEnd(DragEvent),
    TextChanged(String),
    TextSubmitted(String),
    Scroll(ScrollEvent),
    /// The image's natural size, in logical pixels.
    ImageLoaded(Size),
    ImageFailed(String),
    /// A node's new frame, relative to its parent element.
    Layout(Rect),
    /// A navigator's user popped screens natively: how many screens are
    /// left on its stack.
    NavigatorPopped(usize),
    /// The user picked the tab at this index.
    TabSelected(usize),
    /// The user picked this day in a [`DatePicker`](crate::DatePicker).
    DateChanged(crate::Date),
    /// The user picked this time in a [`DatePicker`](crate::DatePicker).
    TimeChanged(crate::Time),
}

impl Event {
    pub fn kind(&self) -> EventKind {
        match self {
            Event::Press(_) => EventKind::Press,
            Event::Tap(_) => EventKind::Tap,
            Event::DoubleTap(_) => EventKind::DoubleTap,
            Event::LongPress(_) => EventKind::LongPress,
            Event::PanStart(_) => EventKind::PanStart,
            Event::PanUpdate(_) => EventKind::PanUpdate,
            Event::PanEnd(_) => EventKind::PanEnd,
            Event::TextChanged(_) => EventKind::TextChanged,
            Event::TextSubmitted(_) => EventKind::TextSubmitted,
            Event::Scroll(_) => EventKind::Scroll,
            Event::ImageLoaded(_) | Event::ImageFailed(_) => EventKind::ImageLoad,
            Event::Layout(_) => EventKind::Layout,
            Event::NavigatorPopped(_) => EventKind::NavigatorPop,
            Event::TabSelected(_) => EventKind::TabSelect,
            Event::DateChanged(_) => EventKind::DateChange,
            Event::TimeChanged(_) => EventKind::TimeChange,
        }
    }
}

/// What an `on_*` setter accepts: a closure, an [`EventHandler`], or an
/// `Option` of one (`None` removes the handler, which for a `Button`
/// disables it, as in Flutter). `M` only tells the impls apart.
pub trait IntoEventHandler<T, M> {
    fn into_event_handler(self) -> Option<EventHandler<T>>;
}

#[doc(hidden)]
pub struct FnMarker;
#[doc(hidden)]
pub struct HandlerMarker;
#[doc(hidden)]
pub struct OptionMarker;

impl<T: 'static, F: FnMut(T) + 'static> IntoEventHandler<T, FnMarker> for F {
    fn into_event_handler(self) -> Option<EventHandler<T>> {
        Some(EventHandler::new(self))
    }
}

impl<T: 'static> IntoEventHandler<T, HandlerMarker> for EventHandler<T> {
    fn into_event_handler(self) -> Option<EventHandler<T>> {
        Some(self)
    }
}

impl<T: 'static> IntoEventHandler<T, OptionMarker> for Option<EventHandler<T>> {
    fn into_event_handler(self) -> Option<EventHandler<T>> {
        self
    }
}

pub(crate) type Handler = Rc<RefCell<dyn FnMut(&Event)>>;

/// A node of the UI tree. Every widget builder converts into one
/// (`impl Into<Widget>`), and components return one.
#[derive(Default)]
pub enum Widget {
    /// Renders nothing (e.g. a false `if` without `else`, or `None`).
    #[default]
    Empty,
    #[doc(hidden)]
    Element(Box<VElement>),
    #[doc(hidden)]
    Fragment(VFragment),
    #[doc(hidden)]
    Component(VComponent),
}

/// How a leaf element is sized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Measure {
    /// By its children and layout properties only.
    None,
    /// By measuring its text (`Backend::measure_text`).
    Text,
    /// By asking the native control (`Backend::measure_node`).
    Native,
    /// A natural size (an image's), scaled down to fit, keeping its aspect
    /// ratio.
    Intrinsic(Size),
}

#[doc(hidden)]
pub struct VElement {
    /// Widget name; elements with different tags are never patched into
    /// each other.
    pub(crate) tag: &'static str,
    /// The native view, or `None` for layout-only widgets.
    pub(crate) kind: Option<NodeKind>,
    pub(crate) key: Option<String>,
    pub(crate) text: Option<TextLayout>,
    pub(crate) props: Vec<(&'static str, PropValue)>,
    pub(crate) styles: Vec<StyleProp>,
    pub(crate) listeners: Vec<(EventKind, Handler)>,
    pub(crate) children: Vec<Widget>,
    pub(crate) layout: LayoutSpec,
    pub(crate) measure: Measure,
    /// The node id once mounted (every element has one, native or not).
    pub(crate) id: Cell<Option<NodeId>>,
    /// Called with the node id when mounted or patched (a
    /// `ScrollController` learns which view it drives).
    pub(crate) attach: Option<Rc<dyn Fn(NodeId)>>,
}

#[doc(hidden)]
pub struct VFragment {
    pub(crate) key: Option<String>,
    pub(crate) children: Vec<Widget>,
}

#[doc(hidden)]
pub struct VComponent {
    pub(crate) key: Option<String>,
    pub(crate) component: Rc<dyn AnyComponent>,
    pub(crate) scope: Cell<Option<ScopeId>>,
}

impl Widget {
    /// Sets the key used to match this widget across renders in a list.
    pub fn with_key(self, key: impl fmt::Display) -> Widget {
        self.set_key(key_string(key))
    }

    #[doc(hidden)]
    pub fn set_key(mut self, key: Option<String>) -> Widget {
        match &mut self {
            Widget::Empty => {}
            Widget::Element(e) => e.key = key,
            Widget::Fragment(f) => f.key = key,
            Widget::Component(c) => c.key = key,
        }
        self
    }

    pub(crate) fn key(&self) -> Option<&str> {
        match self {
            Widget::Empty => None,
            Widget::Element(e) => e.key.as_deref(),
            Widget::Fragment(f) => f.key.as_deref(),
            Widget::Component(c) => c.key.as_deref(),
        }
    }

    pub(crate) fn fragment(children: Vec<Widget>) -> Widget {
        Widget::Fragment(VFragment {
            key: None,
            children,
        })
    }
}

/// Clones produce an unmounted copy (native ids and scopes are not copied),
/// so a `Widget` can be passed around as a prop.
impl Clone for Widget {
    fn clone(&self) -> Self {
        match self {
            Widget::Empty => Widget::Empty,
            Widget::Element(e) => Widget::Element(Box::new(VElement {
                tag: e.tag,
                kind: e.kind,
                key: e.key.clone(),
                text: e.text.clone(),
                props: e.props.clone(),
                styles: e.styles.clone(),
                listeners: e.listeners.clone(),
                children: e.children.clone(),
                layout: e.layout.clone(),
                measure: e.measure,
                id: Cell::new(None),
                attach: e.attach.clone(),
            })),
            Widget::Fragment(f) => Widget::Fragment(VFragment {
                key: f.key.clone(),
                children: f.children.clone(),
            }),
            Widget::Component(c) => Widget::Component(VComponent {
                key: c.key.clone(),
                component: c.component.clone(),
                scope: Cell::new(None),
            }),
        }
    }
}

/// Widgets never compare equal, so a component that receives a `Widget`
/// prop (e.g. `child`) re-renders whenever its parent does.
impl PartialEq for Widget {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

impl fmt::Debug for Widget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Widget::Empty => f.write_str("Empty"),
            Widget::Element(e) => f
                .debug_struct(e.tag)
                .field("key", &e.key)
                .field("text", &e.text)
                .field("props", &e.props)
                .field("styles", &e.styles)
                .field("children", &e.children)
                .finish(),
            Widget::Fragment(fr) => f
                .debug_struct("Fragment")
                .field("key", &fr.key)
                .field("children", &fr.children)
                .finish(),
            Widget::Component(c) => f
                .debug_struct("Component")
                .field("name", &c.component.name())
                .field("key", &c.key)
                .finish(),
        }
    }
}

/// `None` renders nothing.
impl<W: Into<Widget>> From<Option<W>> for Widget {
    fn from(w: Option<W>) -> Widget {
        w.map_or(Widget::Empty, Into::into)
    }
}

/// A `Vec` of widgets renders as a fragment.
impl<W: Into<Widget>> From<Vec<W>> for Widget {
    fn from(ws: Vec<W>) -> Widget {
        Widget::fragment(ws.into_iter().map(Into::into).collect())
    }
}

/// Collects children: anything iterable whose items convert into `Widget`
/// (`Vec`, arrays, iterators, `Option`).
pub(crate) fn collect_children<I>(children: I) -> Vec<Widget>
where
    I: IntoIterator,
    I::Item: Into<Widget>,
{
    children.into_iter().map(Into::into).collect()
}

/// Builds an array of [`Widget`]s from widgets of different types, for
/// `.children(...)`: `Column::new().children(widgets![Text::new("a"), Button::new()])`.
#[macro_export]
macro_rules! widgets {
    ($($w:expr),* $(,)?) => {
        [$($crate::Widget::from($w)),*]
    };
}

pub(crate) fn key_string(key: impl fmt::Display) -> Option<String> {
    Some(key.to_string())
}

// ---------------------------------------------------------------------------
// Components

/// Props of a component. Generated by `#[component]`.
pub trait Properties: Clone + 'static {
    /// Whether a re-rendering parent can skip re-rendering this component.
    fn memo_eq(&self, other: &Self) -> bool;
}

impl Properties for () {
    fn memo_eq(&self, _: &Self) -> bool {
        true
    }
}

pub(crate) trait AnyComponent {
    fn render(&self) -> Widget;
    /// Identity of the component function.
    fn fn_id(&self) -> TypeId;
    fn props_eq(&self, other: &dyn AnyComponent) -> bool;
    fn as_any(&self) -> &dyn Any;
    /// The props, for widgets that read their children's (`Tabs`).
    fn props_any(&self) -> &dyn Any;
    fn name(&self) -> &'static str;
}

struct ComponentImpl<F, P> {
    f: F,
    props: P,
}

impl<F, P> AnyComponent for ComponentImpl<F, P>
where
    F: Fn(P) -> Widget + 'static,
    P: Properties,
{
    fn render(&self) -> Widget {
        (self.f)(self.props.clone())
    }
    fn fn_id(&self) -> TypeId {
        TypeId::of::<F>()
    }
    fn props_eq(&self, other: &dyn AnyComponent) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| self.props.memo_eq(&o.props))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn props_any(&self) -> &dyn Any {
        &self.props
    }
    fn name(&self) -> &'static str {
        std::any::type_name::<F>()
    }
}

/// The props of `w` if it is a component whose props are a `P`; fragments
/// (from `for` and `if` in a children list) are looked through by
/// [`flatten`].
pub(crate) fn props_of<P: 'static>(w: &Widget) -> Option<&P> {
    match w {
        Widget::Component(c) => c.component.props_any().downcast_ref::<P>(),
        _ => None,
    }
}

/// `w`'s widgets, fragments flattened and `Empty`s dropped.
pub(crate) fn flatten(w: &Widget, out: &mut Vec<Widget>) {
    match w {
        Widget::Empty => {}
        Widget::Fragment(f) => {
            for c in &f.children {
                flatten(c, out);
            }
        }
        other => out.push(other.clone()),
    }
}

/// A component widget: `render` is called with `props` when it renders.
/// `#[component]` generates calls to this; you rarely need it directly.
pub fn component<F, P>(render: F, props: P) -> Widget
where
    F: Fn(P) -> Widget + 'static,
    P: Properties,
{
    Widget::Component(VComponent {
        key: None,
        component: Rc::new(ComponentImpl { f: render, props }),
        scope: Cell::new(None),
    })
}

/// A component without props from a closure (handy in tests).
pub fn component_fn<F>(render: F) -> Widget
where
    F: Fn() -> Widget + 'static,
{
    component(move |()| render(), ())
}

/// A callback prop, e.g. `on_select: EventHandler<usize>`. Never equal to
/// another handler, so it does not stop a component from re-rendering.
pub struct EventHandler<T: 'static = ()>(Rc<RefCell<dyn FnMut(T)>>);

impl<T: 'static> EventHandler<T> {
    pub fn new(f: impl FnMut(T) + 'static) -> Self {
        EventHandler(Rc::new(RefCell::new(f)))
    }

    pub fn call(&self, value: T) {
        (self.0.borrow_mut())(value);
    }
}

impl<T: 'static> Clone for EventHandler<T> {
    fn clone(&self) -> Self {
        EventHandler(self.0.clone())
    }
}

impl<T: 'static> PartialEq for EventHandler<T> {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

impl<T: 'static> fmt::Debug for EventHandler<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EventHandler")
    }
}

// ---------------------------------------------------------------------------
// Built-in widgets

pub(crate) fn element(tag: &'static str, kind: Option<NodeKind>, layout: LayoutKind) -> VElement {
    VElement {
        tag,
        kind,
        key: None,
        text: None,
        props: Vec::new(),
        styles: Vec::new(),
        listeners: Vec::new(),
        children: Vec::new(),
        layout: LayoutSpec::new(layout),
        measure: Measure::None,
        id: Cell::new(None),
        attach: None,
    }
}

impl VElement {
    pub(crate) fn set_style(&mut self, prop: StyleProp) {
        self.styles.retain(|p| p.slot() != prop.slot());
        self.styles.push(prop);
    }

    /// Sets (or with `None` removes) the handler for `kind`; `pick` extracts
    /// the handler's argument from the event.
    pub(crate) fn on<T: 'static>(
        &mut self,
        kind: EventKind,
        handler: Option<EventHandler<T>>,
        pick: fn(&Event) -> Option<T>,
    ) {
        self.listeners.retain(|(k, _)| *k != kind);
        if let Some(h) = handler {
            let handler: Handler = Rc::new(RefCell::new(move |event: &Event| {
                if let Some(value) = pick(event) {
                    h.call(value);
                }
            }));
            self.listeners.push((kind, handler));
        }
    }

    pub(crate) fn set_prop(&mut self, name: &'static str, value: PropValue) {
        self.props.retain(|(k, _)| *k != name);
        self.props.push((name, value));
    }

    /// Sets `name` to `value`, or removes it (back to the native default)
    /// when `value` is `None`.
    pub(crate) fn set_or_remove(&mut self, name: &'static str, value: Option<PropValue>) {
        self.props.retain(|(k, _)| *k != name);
        if let Some(value) = value {
            self.props.push((name, value));
        }
    }
}

macro_rules! into_widget {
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

/// Setters shared by `Row` and `Column`.
macro_rules! flex_setters {
    ($ty:ident) => {
        impl $ty {
            /// The widgets to lay out: a `Vec`, an array, an iterator or an
            /// `Option` of anything that converts into [`Widget`]. Use
            /// [`widgets!`](crate::widgets) to mix widget types.
            pub fn children<I>(mut self, children: I) -> Self
            where
                I: IntoIterator,
                I::Item: Into<Widget>,
            {
                self.0.children = collect_children(children);
                self
            }

            /// Placement along the main axis (default `Start`).
            pub fn main_axis_alignment(mut self, value: MainAxisAlignment) -> Self {
                if let LayoutKind::Flex { main, .. } = &mut self.0.layout.kind {
                    *main = value;
                }
                self
            }

            /// Placement across the main axis (default `Center`).
            pub fn cross_axis_alignment(mut self, value: CrossAxisAlignment) -> Self {
                if let LayoutKind::Flex { cross, .. } = &mut self.0.layout.kind {
                    *cross = value;
                }
                self
            }

            /// Whether to take all the space along the main axis (default
            /// `Max`) or only what the children need (`Min`).
            pub fn main_axis_size(mut self, value: MainAxisSize) -> Self {
                if let LayoutKind::Flex { size, .. } = &mut self.0.layout.kind {
                    *size = value;
                }
                self
            }

            /// Space between consecutive children.
            pub fn spacing(mut self, value: impl IntoDp) -> Self {
                if let LayoutKind::Flex { spacing, .. } = &mut self.0.layout.kind {
                    *spacing = value.into_dp();
                }
                self
            }
        }

        into_widget!($ty);
    };
}

fn flex(tag: &'static str, axis: Axis) -> VElement {
    element(
        tag,
        None,
        LayoutKind::Flex {
            axis,
            main: MainAxisAlignment::Start,
            cross: CrossAxisAlignment::Center,
            size: MainAxisSize::Max,
            spacing: 0.0,
        },
    )
}

/// Lays out its children in a vertical line.
///
/// `Column::new().spacing(8).children([...])`
pub struct Column(VElement);

impl Column {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Column(flex("Column", Axis::Vertical))
    }
}

flex_setters!(Column);

/// Lays out its children in a horizontal line.
///
/// `Row::new().children([...])`
pub struct Row(VElement);

impl Row {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Row(flex("Row", Axis::Horizontal))
    }
}

flex_setters!(Row);

/// A box that can paint a background and size, pad, constrain and align
/// its child.
///
/// `Container::new().padding(EdgeInsets::all(8)).color(Colors::BLUE).child(..)`
///
/// Without a child and without a size it expands to fill its parent (when
/// the parent's size is bounded), like Flutter's `Container`.
pub struct Container(VElement);

impl Container {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Container(element("Container", Some(NodeKind::View), LayoutKind::Box))
    }

    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.0.children = vec![child.into()];
        self
    }

    /// Space inside the box, around the child.
    pub fn padding(mut self, padding: EdgeInsets) -> Self {
        self.0.layout.padding = padding;
        self
    }

    /// Space outside the box.
    pub fn margin(mut self, margin: EdgeInsets) -> Self {
        self.0.layout.margin = margin;
        self
    }

    /// Background color.
    /// Fills the box. Replaces a `decoration` (use its `color` to combine).
    pub fn color(mut self, color: Color) -> Self {
        self.0
            .styles
            .retain(|p| !matches!(p, StyleProp::Decoration(_)));
        self.0.layout.border = EdgeInsets::ZERO;
        self.0.set_style(StyleProp::Background(color));
        self
    }

    /// Paints the box (fill, border, rounded corners, shadows); the border
    /// insets the child. Replaces a `color`.
    pub fn decoration(mut self, decoration: BoxDecoration) -> Self {
        self.0
            .styles
            .retain(|p| !matches!(p, StyleProp::Background(_)));
        self.0.layout.border = decoration.padding();
        self.0.set_style(StyleProp::Decoration(decoration));
        self
    }

    pub fn width(mut self, width: impl crate::layout::IntoDimension) -> Self {
        self.0.layout.width = Some(width.into_dimension());
        self
    }

    pub fn height(mut self, height: impl crate::layout::IntoDimension) -> Self {
        self.0.layout.height = Some(height.into_dimension());
        self
    }

    /// Places the child within the box; the box then expands to fill its
    /// parent (when bounded).
    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.0.layout.kind = LayoutKind::Aligned(alignment);
        self
    }

    /// Minimum and maximum size.
    pub fn constraints(mut self, constraints: BoxConstraints) -> Self {
        self.0.layout.constraints = constraints;
        self
    }
}

impl From<Container> for Widget {
    fn from(mut c: Container) -> Widget {
        if c.0.children.is_empty() {
            c.0.layout.fill = [true, true];
        }
        Widget::Element(Box::new(c.0))
    }
}

impl Container {
    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.0.key = key_string(key);
        self
    }
}

/// A run of text. Use [`text!`](../nilk/macro.text.html) for interpolation.
///
/// `Text::new("Hello")`
///
/// `Text::new("Hello").style(TextStyle::new().font_size(20)).max_lines(1)`
/// `Text::rich(TextSpan::new().text("a").children([...]))`
pub struct Text(VElement);

impl Text {
    pub fn new(data: impl Into<String>) -> Self {
        Text::with_layout(TextLayout::new(data))
    }

    /// Text in several styles.
    pub fn rich(span: impl Into<TextSpan>) -> Self {
        Text::with_layout(TextLayout::rich(&span.into()))
    }

    fn with_layout(layout: TextLayout) -> Self {
        let mut e = element("Text", Some(NodeKind::Text), LayoutKind::Leaf);
        e.text = Some(layout);
        e.measure = Measure::Text;
        Text(e)
    }

    fn layout(&mut self) -> &mut TextLayout {
        self.0.text.get_or_insert_default()
    }

    /// The style of the whole text (spans of `Text::rich` override it): a
    /// [`TextStyle`](crate::TextStyle), a React Native-style [`Style`](crate::Style)
    /// (whose text properties apply), or an array, slice, `Vec`, `Option` or
    /// tuple of up to six styles (use an array or `Vec` for more), merged left
    /// to right.
    ///
    /// Calling `style` more than once merges into the existing style: earlier
    /// fields stay wherever the later style leaves them unset.
    pub fn style(mut self, style: impl crate::rn::TextStyleSource) -> Self {
        style.apply_to(self.layout());
        self
    }

    pub fn text_align(mut self, align: TextAlign) -> Self {
        self.layout().align = align;
        self
    }

    /// At most this many lines; what doesn't fit is cut per `overflow`.
    pub fn max_lines(mut self, lines: u32) -> Self {
        self.layout().max_lines = Some(lines);
        self
    }

    pub fn overflow(mut self, overflow: TextOverflow) -> Self {
        self.layout().overflow = overflow;
        self
    }

    /// Whether lines wrap at the available width (default `true`).
    pub fn soft_wrap(mut self, wrap: bool) -> Self {
        self.layout().soft_wrap = wrap;
        self
    }

    pub fn text_width_basis(mut self, basis: TextWidthBasis) -> Self {
        self.layout().width_basis = basis;
        self
    }
}

into_widget!(Text);

/// A native push button.
///
/// `Button::new().label("+1").on_pressed(|_| ...)`
pub struct Button(VElement);

impl Button {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("Button", Some(NodeKind::Button), LayoutKind::Leaf);
        e.measure = Measure::Native;
        Button(e)
    }

    /// The button's text.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.0.set_prop("label", PropValue::Str(label.into()));
        self
    }

    /// Whether the button can be pressed (default `true`).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.0.set_prop("enabled", PropValue::Bool(enabled));
        self
    }

    /// Called when the button is pressed: a closure, an `EventHandler`, or
    /// `None`, which disables the button (as in Flutter).
    pub fn on_pressed<M>(mut self, handler: impl IntoEventHandler<PressEvent, M>) -> Self {
        let handler = handler.into_event_handler();
        if handler.is_none() {
            self.0.set_prop("enabled", PropValue::Bool(false));
        }
        self.0.on(EventKind::Press, handler, |e| match e {
            Event::Press(p) => Some(*p),
            _ => None,
        });
        self
    }

    /// React Native's name for [`on_pressed`](Self::on_pressed).
    pub fn on_press<M>(self, handler: impl IntoEventHandler<PressEvent, M>) -> Self {
        self.on_pressed(handler)
    }
}

into_widget!(Button);

/// Groups widgets without adding a node.
///
/// `Fragment::new().children([...])`
pub struct Fragment(VFragment);

impl Fragment {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Fragment(VFragment {
            key: None,
            children: Vec::new(),
        })
    }

    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Widget>,
    {
        self.0.children = collect_children(children);
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.0.key = key_string(key);
        self
    }
}

impl From<Fragment> for Widget {
    fn from(f: Fragment) -> Widget {
        Widget::Fragment(f.0)
    }
}
