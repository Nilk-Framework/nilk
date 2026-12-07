//! The widget tree: what components return, built with builders or `ui!`.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::backend::{EventKind, NodeId, NodeKind, PropValue};
use crate::reactive::ScopeId;

/// A press on a button. Carries no data yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PressEvent;

/// An event reported by the native side.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Press(PressEvent),
}

impl Event {
    pub fn kind(&self) -> EventKind {
        match self {
            Event::Press(_) => EventKind::Press,
        }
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

#[doc(hidden)]
pub struct VElement {
    pub(crate) kind: NodeKind,
    pub(crate) key: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) props: Vec<(&'static str, PropValue)>,
    pub(crate) listeners: Vec<(EventKind, Handler)>,
    pub(crate) children: Vec<Widget>,
    pub(crate) native: Cell<Option<NodeId>>,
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
                kind: e.kind,
                key: e.key.clone(),
                text: e.text.clone(),
                props: e.props.clone(),
                listeners: e.listeners.clone(),
                children: e.children.clone(),
                native: Cell::new(None),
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
                .debug_struct("Element")
                .field("kind", &e.kind)
                .field("key", &e.key)
                .field("text", &e.text)
                .field("props", &e.props)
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
fn collect_children<I>(children: I) -> Vec<Widget>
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

fn key_string(key: impl fmt::Display) -> Option<String> {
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
    fn name(&self) -> &'static str {
        std::any::type_name::<F>()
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

fn element(kind: NodeKind) -> VElement {
    VElement {
        kind,
        key: None,
        text: None,
        props: Vec::new(),
        listeners: Vec::new(),
        children: Vec::new(),
        native: Cell::new(None),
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

/// Lays out its children in a vertical stack.
///
/// `Column::new().children([...])`
pub struct Column(VElement);

impl Column {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Column(element(NodeKind::Column))
    }

    /// The widgets in the column: a `Vec`, an array, an iterator or an
    /// `Option` of anything that converts into [`Widget`]. Use
    /// [`widgets!`](crate::widgets) to mix widget types in one array.
    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Widget>,
    {
        self.0.children = collect_children(children);
        self
    }
}

into_widget!(Column);

/// A run of text. Use [`text!`](../nilk/macro.text.html) for interpolation.
///
/// `Text::new("Hello")`
pub struct Text(VElement);

impl Text {
    pub fn new(data: impl Into<String>) -> Self {
        let mut e = element(NodeKind::Text);
        e.text = Some(data.into());
        Text(e)
    }
}

into_widget!(Text);

/// A push button.
///
/// `Button::new().label("+1").on_pressed(|_| ...)`
pub struct Button(VElement);

impl Button {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Button(element(NodeKind::Button))
    }

    /// The button's text.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.0.props.retain(|(k, _)| *k != "label");
        self.0.props.push(("label", PropValue::Str(label.into())));
        self
    }

    /// Whether the button can be pressed (default `true`).
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.0.props.retain(|(k, _)| *k != "enabled");
        self.0.props.push(("enabled", PropValue::Bool(enabled)));
        self
    }

    /// Called when the button is pressed.
    pub fn on_pressed(mut self, mut handler: impl FnMut(PressEvent) + 'static) -> Self {
        let handler: Handler = Rc::new(RefCell::new(move |event: &Event| {
            let Event::Press(press) = event;
            handler(*press);
        }));
        self.0.listeners.retain(|(k, _)| *k != EventKind::Press);
        self.0.listeners.push((EventKind::Press, handler));
        self
    }
}

into_widget!(Button);

/// Groups widgets without adding a native node.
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
