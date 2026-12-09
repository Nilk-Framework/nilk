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

use crate::decoration::{Border, BorderSide, BoxDecoration, BoxShadow, Offset};
use crate::interactive::{InputDecoration, TextField, TextInputAction, TextInputType};
use crate::layout::{
    Axis, BoxConstraints, CrossAxisAlignment, EdgeInsets, FlexFactors, Insets, IntoDp,
    MainAxisAlignment, WrapAlignment,
};
use crate::layout_widgets::Transform;
use crate::layout_widgets::{ClipRRect, Expanded, Opacity, Padding, Wrap};
use crate::scroll::{ListView, ScrollController};
use crate::style::{BorderRadius, Color, ViewTransform};
use crate::text::{
    FontStyle, FontWeight, TextAlign, TextDecoration, TextDecorationStyle, TextLayout, TextShadow,
    TextStyle,
};
use crate::widget::{Column, Container, IntoEventHandler, Row, Widget, collect_children};

/// `justify_content`: placement along a `View`'s main axis.
pub type JustifyContent = MainAxisAlignment;
/// `align_items`: placement across a `View`'s main axis.
pub type AlignItems = CrossAxisAlignment;

/// `align_self`: a child's own placement across its parent's main axis.
pub type AlignSelf = CrossAxisAlignment;

/// How a [`View`] is placed (`position`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Position {
    /// In its parent's flow, like every view (the default).
    #[default]
    Relative,
    /// Out of the flow, at `top`/`left`/`right`/`bottom` from the parent's
    /// padding box; siblings lay out as if it weren't there.
    Absolute,
}

/// Whether a [`View`]'s children wrap onto more lines (`flex_wrap`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlexWrap {
    /// One line (the default).
    #[default]
    NoWrap,
    /// As many lines as needed (a `Wrap`).
    Wrap,
}

/// Whether a [`View`] clips its children to its bounds (`overflow`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overflow {
    /// Children may draw outside (the default).
    #[default]
    Visible,
    /// Children are clipped to the view's rounded bounds.
    Hidden,
}

/// Case changes applied to a `Text` (`text_transform`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextTransform {
    #[default]
    None,
    Uppercase,
    Lowercase,
    /// The first letter of each word in capitals.
    Capitalize,
}

impl TextTransform {
    /// `text` with the transform applied.
    pub fn apply(self, text: &str) -> String {
        match self {
            TextTransform::None => text.to_string(),
            TextTransform::Uppercase => text.to_uppercase(),
            TextTransform::Lowercase => text.to_lowercase(),
            TextTransform::Capitalize => {
                let mut out = String::with_capacity(text.len());
                let mut start = true;
                for c in text.chars() {
                    if start && c.is_alphanumeric() {
                        out.extend(c.to_uppercase());
                    } else {
                        out.push(c);
                    }
                    start = c.is_whitespace();
                }
                out
            }
        }
    }
}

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
    pub position: Option<Position>,
    /// Insets of an absolutely positioned view.
    pub top: Option<f32>,
    pub left: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub flex_wrap: Option<FlexWrap>,
    pub align_self: Option<AlignSelf>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub flex_basis: Option<f32>,
    pub min_width: Option<f32>,
    pub max_width: Option<f32>,
    pub min_height: Option<f32>,
    pub max_height: Option<f32>,
    /// Width divided by height.
    pub aspect_ratio: Option<f32>,
    pub overflow: Option<Overflow>,
    pub border_top_left_radius: Option<f32>,
    pub border_top_right_radius: Option<f32>,
    pub border_bottom_right_radius: Option<f32>,
    pub border_bottom_left_radius: Option<f32>,
    pub border_top_width: Option<f32>,
    pub border_right_width: Option<f32>,
    pub border_bottom_width: Option<f32>,
    pub border_left_width: Option<f32>,
    pub border_top_color: Option<Color>,
    pub border_right_color: Option<Color>,
    pub border_bottom_color: Option<Color>,
    pub border_left_color: Option<Color>,
    pub shadow_color: Option<Color>,
    pub shadow_offset: Option<Offset>,
    /// 0.0-1.0; no shadow is drawn while it is 0 (the default), as on iOS.
    pub shadow_opacity: Option<f32>,
    pub shadow_radius: Option<f32>,
    /// A Material-style shadow of this height, in logical pixels.
    pub elevation: Option<f32>,
    /// Moves, scales and rotates the view as drawn; layout ignores it.
    pub transform: Option<ViewTransform>,
    /// Drawing order among siblings: higher on top (default 0).
    pub z_index: Option<i32>,
    // Text.
    pub color: Option<Color>,
    pub font_size: Option<f32>,
    pub font_weight: Option<FontWeight>,
    pub text_align: Option<TextAlign>,
    /// A font family name; the system font when unknown.
    pub font_family: Option<&'static str>,
    pub font_style: Option<FontStyle>,
    pub letter_spacing: Option<f32>,
    /// The height of a line, in logical pixels.
    pub line_height: Option<f32>,
    pub text_decoration_line: Option<TextDecoration>,
    pub text_decoration_color: Option<Color>,
    pub text_decoration_style: Option<TextDecorationStyle>,
    pub text_transform: Option<TextTransform>,
    pub text_shadow_color: Option<Color>,
    pub text_shadow_offset: Option<Offset>,
    pub text_shadow_radius: Option<f32>,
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
    /// `Position::Absolute` takes the view out of its parent's flow.
    position: position = Position => |v| v;
    top: top = impl IntoDp => IntoDp::into_dp;
    left: left = impl IntoDp => IntoDp::into_dp;
    right: right = impl IntoDp => IntoDp::into_dp;
    bottom: bottom = impl IntoDp => IntoDp::into_dp;
    flex_wrap: flex_wrap = FlexWrap => |v| v;
    align_self: align_self = AlignSelf => |v| v;
    flex_grow: flex_grow = f32 => |v| v;
    flex_shrink: flex_shrink = f32 => |v| v;
    flex_basis: flex_basis = impl IntoDp => IntoDp::into_dp;
    min_width: min_width = impl IntoDp => IntoDp::into_dp;
    max_width: max_width = impl IntoDp => IntoDp::into_dp;
    min_height: min_height = impl IntoDp => IntoDp::into_dp;
    max_height: max_height = impl IntoDp => IntoDp::into_dp;
    /// Width divided by height.
    aspect_ratio: aspect_ratio = f32 => |v| v;
    overflow: overflow = Overflow => |v| v;
    border_top_left_radius: border_top_left_radius = impl IntoDp => IntoDp::into_dp;
    border_top_right_radius: border_top_right_radius = impl IntoDp => IntoDp::into_dp;
    border_bottom_right_radius: border_bottom_right_radius = impl IntoDp => IntoDp::into_dp;
    border_bottom_left_radius: border_bottom_left_radius = impl IntoDp => IntoDp::into_dp;
    border_top_width: border_top_width = impl IntoDp => IntoDp::into_dp;
    border_right_width: border_right_width = impl IntoDp => IntoDp::into_dp;
    border_bottom_width: border_bottom_width = impl IntoDp => IntoDp::into_dp;
    border_left_width: border_left_width = impl IntoDp => IntoDp::into_dp;
    border_top_color: border_top_color = Color => |v| v;
    border_right_color: border_right_color = Color => |v| v;
    border_bottom_color: border_bottom_color = Color => |v| v;
    border_left_color: border_left_color = Color => |v| v;
    shadow_color: shadow_color = Color => |v| v;
    shadow_offset: shadow_offset = Offset => |v| v;
    /// 0.0-1.0; the shadow is drawn only when it is above 0.
    shadow_opacity: shadow_opacity = f32 => |v| v;
    shadow_radius: shadow_radius = impl IntoDp => IntoDp::into_dp;
    elevation: elevation = impl IntoDp => IntoDp::into_dp;
    /// `ViewTransform::new().rotate(45).scale(1.2)`.
    transform: transform = ViewTransform => |v| v;
    /// Higher draws on top of its siblings.
    z_index: z_index = i32 => |v| v;
    font_family: font_family = &'static str => |v| v;
    font_style: font_style = FontStyle => |v| v;
    letter_spacing: letter_spacing = impl IntoDp => IntoDp::into_dp;
    /// The height of a line, in logical pixels.
    line_height: line_height = impl IntoDp => IntoDp::into_dp;
    text_decoration_line: text_decoration_line = TextDecoration => |v| v;
    text_decoration_color: text_decoration_color = Color => |v| v;
    text_decoration_style: text_decoration_style = TextDecorationStyle => |v| v;
    text_transform: text_transform = TextTransform => |v| v;
    /// The text shadow is drawn when any `text_shadow_*` is set.
    text_shadow_color: text_shadow_color = Color => |v| v;
    text_shadow_offset: text_shadow_offset = Offset => |v| v;
    text_shadow_radius: text_shadow_radius = impl IntoDp => IntoDp::into_dp;
}

impl Style {
    /// The corner radii: `border_radius`, overridden per corner.
    fn radius(&self) -> Option<BorderRadius> {
        let r = self.border_radius.unwrap_or(0.0);
        let corners = [
            self.border_top_left_radius,
            self.border_top_right_radius,
            self.border_bottom_right_radius,
            self.border_bottom_left_radius,
        ];
        if self.border_radius.is_none() && corners.iter().all(Option::is_none) {
            return None;
        }
        Some(BorderRadius {
            top_left: corners[0].unwrap_or(r),
            top_right: corners[1].unwrap_or(r),
            bottom_right: corners[2].unwrap_or(r),
            bottom_left: corners[3].unwrap_or(r),
        })
    }

    /// The border: `border_width`/`border_color`, overridden per side.
    fn border(&self) -> Option<Border> {
        let black = Color::new(0xFF00_0000);
        let side = |w: Option<f32>, c: Option<Color>| BorderSide {
            color: c.or(self.border_color).unwrap_or(black),
            width: w.or(self.border_width).unwrap_or(0.0),
        };
        let border = Border {
            top: side(self.border_top_width, self.border_top_color),
            right: side(self.border_right_width, self.border_right_color),
            bottom: side(self.border_bottom_width, self.border_bottom_color),
            left: side(self.border_left_width, self.border_left_color),
        };
        [border.top, border.right, border.bottom, border.left]
            .iter()
            .any(|s| s.width > 0.0)
            .then_some(border)
    }

    /// The shadows: `shadow_*` (iOS's defaults: black, 3 up, radius 3),
    /// drawn while `shadow_opacity` is above 0, then `elevation`.
    fn shadows(&self) -> Vec<BoxShadow> {
        let mut shadows = Vec::new();
        let opacity = self.shadow_opacity.unwrap_or(0.0);
        if opacity > 0.0 {
            let color = self.shadow_color.unwrap_or(Color::new(0xFF00_0000));
            shadows.push(BoxShadow {
                color: color.with_opacity(f32::from(color.alpha()) / 255.0 * opacity.min(1.0)),
                offset: self.shadow_offset.unwrap_or(Offset { dx: 0.0, dy: -3.0 }),
                blur_radius: self.shadow_radius.unwrap_or(3.0),
                spread_radius: 0.0,
            });
        }
        if let Some(e) = self.elevation.filter(|e| *e > 0.0) {
            // Close to Material's key shadow at this elevation.
            shadows.push(BoxShadow {
                color: Color::new(0xFF00_0000).with_opacity(0.24),
                offset: Offset {
                    dx: 0.0,
                    dy: e / 2.0,
                },
                blur_radius: e,
                spread_radius: 0.0,
            });
        }
        shadows
    }

    fn insets(&self) -> Insets {
        Insets {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }

    fn constraints(&self) -> Option<BoxConstraints> {
        let set = [
            self.min_width,
            self.max_width,
            self.min_height,
            self.max_height,
        ];
        if set.iter().all(Option::is_none) {
            return None;
        }
        Some(BoxConstraints {
            min_width: self.min_width.unwrap_or(0.0),
            max_width: self.max_width.unwrap_or(f32::INFINITY),
            min_height: self.min_height.unwrap_or(0.0),
            max_height: self.max_height.unwrap_or(f32::INFINITY),
        })
    }

    fn is_absolute(&self) -> bool {
        self.position == Some(Position::Absolute)
    }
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
        style.font_style = self.font_style.or(style.font_style);
        style.letter_spacing = self.letter_spacing.or(style.letter_spacing);
        style.decoration = self.text_decoration_line.or(style.decoration);
        style.decoration_color = self.text_decoration_color.or(style.decoration_color);
        style.decoration_style = self.text_decoration_style.or(style.decoration_style);
        if self.text_shadow_color.is_some()
            || self.text_shadow_offset.is_some()
            || self.text_shadow_radius.is_some()
        {
            let base = style.shadow.unwrap_or_default();
            style.shadow = Some(TextShadow {
                color: self.text_shadow_color.unwrap_or(base.color),
                offset: self.text_shadow_offset.unwrap_or(base.offset),
                blur_radius: self.text_shadow_radius.unwrap_or(base.blur_radius),
            });
        }
        if let Some(family) = self.font_family {
            style.font_family = Some(family.to_string());
        }
        if let Some(line) = self.line_height {
            // TextStyle's height is a multiple of the font size.
            let size = style.font_size.unwrap_or(crate::text::DEFAULT_FONT_SIZE);
            style.height = Some(line / size);
        }
        if let Some(align) = self.text_align {
            layout.align = align;
        }
        if let Some(t) = self.text_transform.filter(|t| *t != TextTransform::None) {
            for run in &mut layout.runs {
                run.text = t.apply(&run.text);
            }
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
        // Absolutely positioned children are placed from this view's
        // padding box, so the padding goes on the element that holds them.
        let holds_absolute = v.children.iter().any(is_positioned);
        let padding_inside = holds_absolute && s.padding.is_set();
        let horizontal = s.flex_direction.unwrap_or_default() == FlexDirection::Row;
        let mut w: Widget = if s.flex_wrap == Some(FlexWrap::Wrap) {
            Wrap::new()
                .direction(if horizontal {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                })
                .alignment(wrap_alignment(main))
                .spacing(gap)
                .run_spacing(gap)
                .children(v.children)
                .into()
        } else if horizontal {
            Row::new()
                .main_axis_alignment(main)
                .cross_axis_alignment(cross)
                .spacing(gap)
                .children(v.children)
                .into()
        } else {
            Column::new()
                .main_axis_alignment(main)
                .cross_axis_alignment(cross)
                .spacing(gap)
                .children(v.children)
                .into()
        };
        if padding_inside && let Some(l) = layout_mut(&mut w) {
            l.padding = s.padding.insets();
        }

        if s.overflow == Some(Overflow::Hidden) {
            // Inside the decoration, so shadows stay outside the clip.
            let mut clip = ClipRRect::new();
            if let Some(r) = s.radius() {
                clip = clip.border_radius(r);
            }
            w = clip.child(w).into();
        }

        let radius = s.radius();
        let border = s.border();
        let shadows = s.shadows();
        let decorated = s.background_color.is_some()
            || radius.is_some()
            || border.is_some()
            || !shadows.is_empty();
        let constraints = s.constraints();
        if decorated
            || (s.padding.is_set() && !padding_inside)
            || s.width.is_some()
            || s.height.is_some()
            || constraints.is_some()
            || s.aspect_ratio.is_some()
        {
            let mut c = Container::new();
            if s.padding.is_set() && !padding_inside {
                c = c.padding(s.padding.insets());
            }
            if decorated {
                let mut d = BoxDecoration::new();
                if let Some(color) = s.background_color {
                    d = d.color(color);
                }
                if let Some(r) = radius {
                    d = d.border_radius(r);
                }
                if let Some(b) = border {
                    d = d.border(b);
                }
                if !shadows.is_empty() {
                    d = d.box_shadow(shadows);
                }
                c = c.decoration(d);
            }
            if let Some(width) = s.width {
                c = c.width(width);
            }
            if let Some(height) = s.height {
                c = c.height(height);
            }
            if let Some(constraints) = constraints {
                c = c.constraints(constraints);
            }
            w = c.child(w).into();
            if let Some(ratio) = s.aspect_ratio
                && let Some(l) = layout_mut(&mut w)
            {
                l.aspect_ratio = Some(ratio);
            }
        }
        if let Some(opacity) = s.opacity {
            w = Opacity::new().opacity(opacity).child(w).into();
        }
        if s.transform.is_some() || s.z_index.is_some() {
            // The view its parent draws: margins and flex are layout only.
            let mut t = Transform::new();
            if let Some(transform) = s.transform {
                t = t.transform(transform);
            }
            if let Some(z) = s.z_index {
                t = t.z_index(z);
            }
            w = t.child(w).into();
        }
        if s.margin.is_set() {
            w = Padding::new().padding(s.margin.insets()).child(w).into();
        }
        if let Some(flex) = s.flex {
            w = Expanded::new().flex(flex).child(w).into();
        }
        // How the parent places it: on the outermost element.
        if let Some(l) = layout_mut(&mut w) {
            if s.flex_grow.is_some() || s.flex_shrink.is_some() || s.flex_basis.is_some() {
                l.flex_factors = Some(FlexFactors {
                    grow: s.flex_grow.unwrap_or(0.0),
                    shrink: s.flex_shrink.unwrap_or(0.0),
                    basis: s.flex_basis,
                });
            }
            l.align_self = s.align_self;
            if s.is_absolute() {
                l.position = Some(s.insets());
            }
        }
        match v.key {
            Some(key) => w.with_key(key),
            None => w,
        }
    }
}

/// The layout of `w`'s own element, if it is one.
fn layout_mut(w: &mut Widget) -> Option<&mut crate::layout::LayoutSpec> {
    match w {
        Widget::Element(e) => Some(&mut e.layout),
        _ => None,
    }
}

/// Whether `w` is placed out of its parent's flow.
fn is_positioned(w: &Widget) -> bool {
    matches!(w, Widget::Element(e) if e.layout.position.is_some())
}

fn wrap_alignment(a: MainAxisAlignment) -> WrapAlignment {
    match a {
        MainAxisAlignment::Start => WrapAlignment::Start,
        MainAxisAlignment::End => WrapAlignment::End,
        MainAxisAlignment::Center => WrapAlignment::Center,
        MainAxisAlignment::SpaceBetween => WrapAlignment::SpaceBetween,
        MainAxisAlignment::SpaceAround => WrapAlignment::SpaceAround,
        MainAxisAlignment::SpaceEvenly => WrapAlignment::SpaceEvenly,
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
