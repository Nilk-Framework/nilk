//! React Native-style widgets and styles, for `rsx!` (and builders).
//!
//! Each one is built from existing widgets, so it lays out and renders
//! exactly like the Flutter-style widget it stands for:
//!
//! | React Native | Nilk | Built from |
//! |---|---|---|
//! | `View` + `style` | [`View`] + [`Style`] | `Column`/`Row`, `Container`, `Padding`, `Opacity`, `Expanded` |
//! | `StyleSheet.create` | `StyleSheet!` (in `nilk`) | a [`Style`] per entry |
//! | `TextInput` | [`TextInput`] | `TextField` |
//! | `FlatList` | [`FlatList`] | `ListView` |
//!
//! Names are snake_case, like the rest of Nilk: `on_press`, `font_size`.
//! Layout follows Nilk's (Flutter's) rules. In particular a `View` is a
//! `Column` by default and, like `Column`, centres its children across the
//! main axis; set `align_items: AlignItems::Stretch` for React Native's
//! default.

use std::fmt;
use std::rc::Rc;

use crate::decoration::{Border, BoxDecoration};
use crate::interactive::{InputDecoration, TextField, TextInputAction, TextInputType};
use crate::layout::{Axis, CrossAxisAlignment, EdgeInsets, IntoDp, MainAxisAlignment};
use crate::layout_widgets::{Expanded, Opacity, Padding};
use crate::scroll::{ListView, ScrollController};
use crate::style::{BorderRadius, Color};
use crate::text::{FontWeight, TextAlign, TextLayout, TextStyle};
use crate::widget::{Column, Container, IntoEventHandler, Row, Widget, collect_children};

/// `justify_content`: placement along a `View`'s main axis.
pub type JustifyContent = MainAxisAlignment;
/// `align_items`: placement across a `View`'s main axis.
pub type AlignItems = CrossAxisAlignment;

/// The direction a [`View`] lays out its children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlexDirection {
    /// Top to bottom, like `Column` (the default).
    #[default]
    Column,
    /// Left to right, like `Row`.
    Row,
}

/// A React Native-style style: layout and decoration for a [`View`], text
/// properties for a `Text` (`Text::style` accepts a `Style`). Usually
/// declared with `StyleSheet!`, or built with setters:
/// `Style::new().gap(12).padding(16)`.
///
/// `Style` is `Copy`, so `style={styles.card}` reads it straight out of a
/// style sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub flex_direction: Option<FlexDirection>,
    pub justify_content: Option<JustifyContent>,
    pub align_items: Option<AlignItems>,
    /// Space between children, in logical pixels.
    pub gap: Option<f32>,
    pub padding: Sides,
    pub margin: Sides,
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Share of the free space in the parent `View`, `Row` or `Column`
    /// (wraps the view in `Expanded`).
    pub flex: Option<f32>,
    pub background_color: Option<Color>,
    pub border_radius: Option<f32>,
    pub border_width: Option<f32>,
    pub border_color: Option<Color>,
    pub opacity: Option<f32>,
    // Text.
    pub color: Option<Color>,
    pub font_size: Option<f32>,
    pub font_weight: Option<FontWeight>,
    pub text_align: Option<TextAlign>,
}

/// Padding or margin set per side, per axis or all round. The most
/// specific wins (`padding_top` over `padding_vertical` over `padding`),
/// as in React Native.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides {
    pub all: Option<f32>,
    pub horizontal: Option<f32>,
    pub vertical: Option<f32>,
    pub left: Option<f32>,
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
}

impl Sides {
    fn is_set(&self) -> bool {
        *self != Sides::default()
    }

    /// The resolved insets.
    pub fn insets(&self) -> EdgeInsets {
        let h = self.horizontal.or(self.all).unwrap_or(0.0);
        let v = self.vertical.or(self.all).unwrap_or(0.0);
        EdgeInsets {
            left: self.left.unwrap_or(h),
            top: self.top.unwrap_or(v),
            right: self.right.unwrap_or(h),
            bottom: self.bottom.unwrap_or(v),
        }
    }
}

macro_rules! style_setters {
    ($($(#[$doc:meta])* $name:ident: $field:ident $(. $sub:ident)? = $ty:ty => $conv:expr;)*) => {
        impl Style {
            $(
                $(#[$doc])*
                pub fn $name(mut self, value: $ty) -> Self {
                    #[allow(clippy::redundant_closure_call)]
                    { self.$field $(.$sub)? = Some(($conv)(value)); }
                    self
                }
            )*
        }
    };
}

impl Style {
    pub fn new() -> Style {
        Style::default()
    }
}

style_setters! {
    /// `FlexDirection::Column` (default) or `FlexDirection::Row`.
    flex_direction: flex_direction = FlexDirection => |v| v;
    justify_content: justify_content = JustifyContent => |v| v;
    align_items: align_items = AlignItems => |v| v;
    gap: gap = impl IntoDp => IntoDp::into_dp;
    padding: padding.all = impl IntoDp => IntoDp::into_dp;
    padding_horizontal: padding.horizontal = impl IntoDp => IntoDp::into_dp;
    padding_vertical: padding.vertical = impl IntoDp => IntoDp::into_dp;
    padding_left: padding.left = impl IntoDp => IntoDp::into_dp;
    padding_top: padding.top = impl IntoDp => IntoDp::into_dp;
    padding_right: padding.right = impl IntoDp => IntoDp::into_dp;
    padding_bottom: padding.bottom = impl IntoDp => IntoDp::into_dp;
    margin: margin.all = impl IntoDp => IntoDp::into_dp;
    margin_horizontal: margin.horizontal = impl IntoDp => IntoDp::into_dp;
    margin_vertical: margin.vertical = impl IntoDp => IntoDp::into_dp;
    margin_left: margin.left = impl IntoDp => IntoDp::into_dp;
    margin_top: margin.top = impl IntoDp => IntoDp::into_dp;
    margin_right: margin.right = impl IntoDp => IntoDp::into_dp;
    margin_bottom: margin.bottom = impl IntoDp => IntoDp::into_dp;
    width: width = impl IntoDp => IntoDp::into_dp;
    height: height = impl IntoDp => IntoDp::into_dp;
    flex: flex = impl IntoDp => IntoDp::into_dp;
    background_color: background_color = Color => |v| v;
    border_radius: border_radius = impl IntoDp => IntoDp::into_dp;
    border_width: border_width = impl IntoDp => IntoDp::into_dp;
    border_color: border_color = Color => |v| v;
    /// 0.0 (invisible) to 1.0.
    opacity: opacity = f32 => |v| v;
    /// Text colour.
    color: color = Color => |v| v;
    font_size: font_size = impl IntoDp => IntoDp::into_dp;
    font_weight: font_weight = FontWeight => |v| v;
    text_align: text_align = TextAlign => |v| v;
}

/// What `Text::style` accepts: a [`TextStyle`], or a [`Style`] (whose text
/// properties apply).
pub trait TextStyleSource {
    #[doc(hidden)]
    fn apply_to(self, layout: &mut TextLayout);
}

impl TextStyleSource for TextStyle {
    fn apply_to(self, layout: &mut TextLayout) {
        layout.style = self;
    }
}

impl TextStyleSource for Style {
    fn apply_to(self, layout: &mut TextLayout) {
        let style = &mut layout.style;
        style.color = self.color.or(style.color);
        style.font_size = self.font_size.or(style.font_size);
        style.font_weight = self.font_weight.or(style.font_weight);
        if let Some(align) = self.text_align {
            layout.align = align;
        }
    }
}

/// React Native's `View`: lays out its children in a column (or a row,
/// with `flex_direction`), styled by a [`Style`].
///
/// A `View` becomes the plain widgets its style needs and nothing more: a
/// `View` with only `gap` is exactly a `Column` with `spacing`.
///
/// `View::new().style(Style::new().gap(12)).children(widgets![..])`
#[derive(Default)]
pub struct View {
    style: Style,
    children: Vec<Widget>,
    key: Option<String>,
}

impl View {
    pub fn new() -> Self {
        View::default()
    }

    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// The widgets to lay out: a `Vec`, an array, an iterator or an
    /// `Option` of anything that converts into [`Widget`].
    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<Widget>,
    {
        self.children = collect_children(children);
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.key = Some(key.to_string());
        self
    }
}

impl From<View> for Widget {
    fn from(v: View) -> Widget {
        let s = v.style;
        let main = s.justify_content.unwrap_or_default();
        let cross = s.align_items.unwrap_or_default();
        let gap = s.gap.unwrap_or(0.0);
        let mut w: Widget = match s.flex_direction.unwrap_or_default() {
            FlexDirection::Column => Column::new()
                .main_axis_alignment(main)
                .cross_axis_alignment(cross)
                .spacing(gap)
                .children(v.children)
                .into(),
            FlexDirection::Row => Row::new()
                .main_axis_alignment(main)
                .cross_axis_alignment(cross)
                .spacing(gap)
                .children(v.children)
                .into(),
        };

        let decorated =
            s.background_color.is_some() || s.border_radius.is_some() || s.border_width.is_some();
        if decorated || s.padding.is_set() || s.width.is_some() || s.height.is_some() {
            let mut c = Container::new();
            if s.padding.is_set() {
                c = c.padding(s.padding.insets());
            }
            if decorated {
                let mut d = BoxDecoration::new();
                if let Some(color) = s.background_color {
                    d = d.color(color);
                }
                if let Some(r) = s.border_radius {
                    d = d.border_radius(BorderRadius::circular(r));
                }
                if let Some(width) = s.border_width {
                    let color = s.border_color.unwrap_or(Color::new(0xFF00_0000));
                    d = d.border(Border::all(color, width));
                }
                c = c.decoration(d);
            }
            if let Some(width) = s.width {
                c = c.width(width);
            }
            if let Some(height) = s.height {
                c = c.height(height);
            }
            w = c.child(w).into();
        }
        if let Some(opacity) = s.opacity {
            w = Opacity::new().opacity(opacity).child(w).into();
        }
        if s.margin.is_set() {
            w = Padding::new().padding(s.margin.insets()).child(w).into();
        }
        if let Some(flex) = s.flex {
            w = Expanded::new().flex(flex).child(w).into();
        }
        match v.key {
            Some(key) => w.with_key(key),
            None => w,
        }
    }
}

/// React Native's `TextInput`: a [`TextField`] with React Native's prop
/// names. Controlled, like `TextField`: show `value`, and update it in
/// `on_change_text`.
///
/// `TextInput::new().value(name()).on_change_text(move |s| name.set(s)).placeholder("Name")`
pub struct TextInput(TextField);

impl TextInput {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        TextInput(TextField::new())
    }

    pub fn value(self, value: impl Into<String>) -> Self {
        TextInput(self.0.value(value))
    }

    /// Called with the new text on every edit (`TextField::on_changed`).
    pub fn on_change_text<M>(self, handler: impl IntoEventHandler<String, M>) -> Self {
        TextInput(self.0.on_changed(handler))
    }

    /// Called when the user submits from the keyboard (`on_submitted`).
    pub fn on_submit_editing<M>(self, handler: impl IntoEventHandler<String, M>) -> Self {
        TextInput(self.0.on_submitted(handler))
    }

    /// Shown while the field is empty (`hint_text`).
    pub fn placeholder(self, text: impl Into<String>) -> Self {
        TextInput(self.0.decoration(InputDecoration::new().hint_text(text)))
    }

    /// Hides the text, for passwords (`obscure_text`).
    pub fn secure_text_entry(self, secure: bool) -> Self {
        TextInput(self.0.obscure_text(secure))
    }

    pub fn keyboard_type(self, kind: TextInputType) -> Self {
        TextInput(self.0.keyboard_type(kind))
    }

    /// The keyboard's action button (`text_input_action`).
    pub fn return_key_type(self, action: TextInputAction) -> Self {
        TextInput(self.0.text_input_action(action))
    }

    /// Whether the text can be edited (`enabled`).
    pub fn editable(self, editable: bool) -> Self {
        TextInput(self.0.enabled(editable))
    }

    /// Lines shown before the field scrolls (`max_lines`; Android only).
    pub fn number_of_lines(self, lines: u32) -> Self {
        TextInput(self.0.max_lines(lines))
    }

    /// Key for list diffing.
    pub fn key(self, key: impl fmt::Display) -> Self {
        TextInput(self.0.key(key))
    }
}

impl From<TextInput> for Widget {
    fn from(t: TextInput) -> Widget {
        t.0.into()
    }
}

type RenderItem<T> = Rc<dyn Fn(&T, usize) -> Widget>;

/// React Native's `FlatList`: a virtualized list of `data`, one row per
/// item from `render_item`. A [`ListView`] underneath, so only the rows
/// near the screen exist and their native views are reused.
///
/// Set `data` before `render_item`, so the closure's argument type is
/// known.
///
/// `FlatList::new().data(posts).render_item(|post, i| Text::new(post.title.clone()))`
pub struct FlatList<T: 'static> {
    data: Rc<[T]>,
    render_item: Option<RenderItem<T>>,
    separator: Option<Rc<dyn Fn(usize) -> Widget>>,
    horizontal: bool,
    controller: Option<ScrollController>,
    on_end_reached: Option<crate::widget::EventHandler<()>>,
    threshold: Option<f32>,
    estimated_item_size: Option<f32>,
    key: Option<String>,
}

impl<T: 'static> FlatList<T> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        FlatList {
            data: Rc::from(Vec::new()),
            render_item: None,
            separator: None,
            horizontal: false,
            controller: None,
            on_end_reached: None,
            threshold: None,
            estimated_item_size: None,
            key: None,
        }
    }

    /// The items: a `Vec<T>` or an `Rc<[T]>` (cheap to clone).
    pub fn data(mut self, data: impl Into<Rc<[T]>>) -> Self {
        self.data = data.into();
        self
    }

    /// Builds the row for an item and its index.
    pub fn render_item<W: Into<Widget>>(mut self, f: impl Fn(&T, usize) -> W + 'static) -> Self {
        self.render_item = Some(Rc::new(move |item, i| f(item, i).into()));
        self
    }

    /// Builds the widget between rows `i` and `i + 1`
    /// (`ItemSeparatorComponent`).
    pub fn item_separator<W: Into<Widget>>(mut self, f: impl Fn(usize) -> W + 'static) -> Self {
        self.separator = Some(Rc::new(move |i| f(i).into()));
        self
    }

    /// Scroll sideways instead of down.
    pub fn horizontal(mut self, horizontal: bool) -> Self {
        self.horizontal = horizontal;
        self
    }

    pub fn controller(mut self, controller: ScrollController) -> Self {
        self.controller = Some(controller);
        self
    }

    /// Called once per item count when the end comes within
    /// `on_end_reached_threshold` of the viewport.
    pub fn on_end_reached<M>(mut self, handler: impl IntoEventHandler<(), M>) -> Self {
        self.on_end_reached = handler.into_event_handler();
        self
    }

    /// In logical pixels (React Native's is in screen lengths).
    pub fn on_end_reached_threshold(mut self, distance: impl IntoDp) -> Self {
        self.threshold = Some(distance.into_dp());
        self
    }

    /// The size of a row before it is measured (`estimated_item_extent`).
    pub fn estimated_item_size(mut self, size: impl IntoDp) -> Self {
        self.estimated_item_size = Some(size.into_dp());
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.key = Some(key.to_string());
        self
    }
}

impl<T: 'static> From<FlatList<T>> for Widget {
    fn from(f: FlatList<T>) -> Widget {
        let mut list = match f.separator {
            Some(sep) => ListView::separated().separator_builder(move |i| sep(i)),
            None => ListView::builder(),
        };
        let data = f.data;
        let render = f.render_item;
        list = list
            .item_count(data.len())
            .item_builder(move |i| match &render {
                Some(render) => render(&data[i], i),
                None => Widget::Empty,
            });
        if f.horizontal {
            list = list.scroll_direction(Axis::Horizontal);
        }
        if let Some(c) = f.controller {
            list = list.controller(c);
        }
        if let Some(handler) = f.on_end_reached {
            list = list.on_end_reached(handler);
        }
        if let Some(t) = f.threshold {
            list = list.end_reached_threshold(t);
        }
        if let Some(size) = f.estimated_item_size {
            list = list.estimated_item_extent(size);
        }
        if let Some(key) = f.key {
            list = list.key(key);
        }
        list.into()
    }
}
