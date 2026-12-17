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

use crate::decoration::{Border, BorderSide, BoxDecoration, BoxShadow, LinearGradient, Offset};
use crate::interactive::{InputDecoration, TextField, TextInputAction, TextInputType};
use crate::layout::{
    Alignment, Axis, CrossAxisAlignment, Dimension, EdgeInsets, FlexFactors, Insets, IntoDimension,
    IntoDp, MainAxisAlignment, WrapAlignment,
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

/// The most colors a [`StyleGradient`] holds.
pub const MAX_GRADIENT_COLORS: usize = 8;

/// A linear gradient that fits in a [`Style`], which is `Copy`: up to
/// [`MAX_GRADIENT_COLORS`] colors, held inline. Becomes a [`LinearGradient`]
/// when the view is built; use `BoxDecoration` for more colors, or for a
/// radial or sweep gradient.
///
/// `StyleGradient::new([Colors::BLUE, Colors::PURPLE]).end(Alignment::BOTTOM_CENTER)`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleGradient {
    begin: Alignment,
    end: Alignment,
    colors: [Color; MAX_GRADIENT_COLORS],
    stops: Option<[f32; MAX_GRADIENT_COLORS]>,
    len: usize,
}

impl StyleGradient {
    /// Left to right through `colors`, spread evenly. More than
    /// [`MAX_GRADIENT_COLORS`] colors don't compile.
    pub fn new<const N: usize>(colors: [Color; N]) -> StyleGradient {
        const {
            assert!(
                N <= MAX_GRADIENT_COLORS,
                "a StyleGradient holds at most 8 colors"
            )
        };
        let mut all = [Color::new(0); MAX_GRADIENT_COLORS];
        all[..N].copy_from_slice(&colors);
        StyleGradient {
            begin: Alignment::CENTER_LEFT,
            end: Alignment::CENTER_RIGHT,
            colors: all,
            stops: None,
            len: N,
        }
    }

    pub fn begin(mut self, begin: Alignment) -> Self {
        self.begin = begin;
        self
    }

    pub fn end(mut self, end: Alignment) -> Self {
        self.end = end;
        self
    }

    /// One stop per color, 0.0 to 1.0, increasing. The count must match the
    /// colors'.
    pub fn stops<const N: usize>(mut self, stops: [f32; N]) -> Self {
        assert!(N == self.len, "{N} stops for {} colors", self.len);
        let mut all = [0.0; MAX_GRADIENT_COLORS];
        all[..N].copy_from_slice(&stops);
        self.stops = Some(all);
        self
    }
}

impl From<StyleGradient> for LinearGradient {
    fn from(g: StyleGradient) -> LinearGradient {
        let mut l = LinearGradient::new(g.colors[..g.len].iter().copied())
            .begin(g.begin)
            .end(g.end);
        if let Some(stops) = g.stops {
            l = l.stops(stops[..g.len].iter().copied());
        }
        l
    }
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
    pub width: Option<Dimension>,
    pub height: Option<Dimension>,
    /// Share of the free space in the parent `View`, `Row` or `Column`
    /// (wraps the view in `Expanded`).
    pub flex: Option<f32>,
    pub background_color: Option<Color>,
    /// Painted over `background_color`.
    pub background_gradient: Option<StyleGradient>,
    pub border_radius: Option<f32>,
    pub border_width: Option<f32>,
    pub border_color: Option<Color>,
    pub opacity: Option<f32>,
    pub position: Option<Position>,
    /// Insets of an absolutely positioned view.
    pub top: Option<Dimension>,
    pub left: Option<Dimension>,
    pub right: Option<Dimension>,
    pub bottom: Option<Dimension>,
    pub flex_wrap: Option<FlexWrap>,
    pub align_self: Option<AlignSelf>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub flex_basis: Option<Dimension>,
    pub min_width: Option<Dimension>,
    pub max_width: Option<Dimension>,
    pub min_height: Option<Dimension>,
    pub max_height: Option<Dimension>,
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
    /// The most the system text size may enlarge the text, as a multiple
    /// of its size (React Native's `maxFontSizeMultiplier`).
    pub max_font_size_multiplier: Option<f32>,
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

    /// `self` with the sides `other` sets applied on top. A shorthand in
    /// `other` (`all`, `horizontal`, `vertical`) overrides more specific
    /// sides from `self` on the affected axes while preserving `other`'s own
    /// more specific overrides.
    pub fn merge(self, other: Sides) -> Sides {
        let Sides {
            all,
            horizontal,
            vertical,
            left,
            top,
            right,
            bottom,
        } = self;
        let base = if other.all.is_some() {
            Sides::default()
        } else {
            Sides {
                all,
                horizontal: if other.horizontal.is_some() {
                    None
                } else {
                    horizontal
                },
                vertical: if other.vertical.is_some() {
                    None
                } else {
                    vertical
                },
                left: if other.horizontal.is_some() {
                    None
                } else {
                    left
                },
                right: if other.horizontal.is_some() {
                    None
                } else {
                    right
                },
                top: if other.vertical.is_some() { None } else { top },
                bottom: if other.vertical.is_some() {
                    None
                } else {
                    bottom
                },
            }
        };
        Sides {
            all: other.all.or(base.all),
            horizontal: other.horizontal.or(base.horizontal),
            vertical: other.vertical.or(base.vertical),
            left: other.left.or(base.left),
            top: other.top.or(base.top),
            right: other.right.or(base.right),
            bottom: other.bottom.or(base.bottom),
        }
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

    /// `self` with the properties `other` sets applied on top. Accepts a
    /// [`Style`], an `Option<Style>`, or an array, slice, `Vec` or tuple of
    /// up to six styles (anything implementing [`IntoStyle`]; use an array or
    /// `Vec` for more than six).
    ///
    /// Shorthands in `other` (`padding`, `margin`, `border_radius`,
    /// `border_width`, `border_color`) override more specific sides/corners
    /// from `self` while preserving `other`'s own more specific overrides.
    pub fn merge(self, other: impl IntoStyle) -> Style {
        self.merge_one(other.into_style())
    }

    fn merge_one(self, other: Style) -> Style {
        let Style {
            flex_direction,
            justify_content,
            align_items,
            gap,
            padding,
            margin,
            width,
            height,
            flex,
            background_color,
            background_gradient,
            border_radius,
            border_width,
            border_color,
            opacity,
            position,
            top,
            left,
            right,
            bottom,
            flex_wrap,
            align_self,
            flex_grow,
            flex_shrink,
            flex_basis,
            min_width,
            max_width,
            min_height,
            max_height,
            aspect_ratio,
            overflow,
            border_top_left_radius,
            border_top_right_radius,
            border_bottom_right_radius,
            border_bottom_left_radius,
            border_top_width,
            border_right_width,
            border_bottom_width,
            border_left_width,
            border_top_color,
            border_right_color,
            border_bottom_color,
            border_left_color,
            shadow_color,
            shadow_offset,
            shadow_opacity,
            shadow_radius,
            elevation,
            transform,
            z_index,
            color,
            font_size,
            font_weight,
            text_align,
            font_family,
            font_style,
            letter_spacing,
            line_height,
            text_decoration_line,
            text_decoration_color,
            text_decoration_style,
            text_transform,
            text_shadow_color,
            text_shadow_offset,
            text_shadow_radius,
            max_font_size_multiplier,
        } = self;
        let clear_radius = other.border_radius.is_some();
        let clear_bw = other.border_width.is_some();
        let clear_bc = other.border_color.is_some();
        Style {
            flex_direction: other.flex_direction.or(flex_direction),
            justify_content: other.justify_content.or(justify_content),
            align_items: other.align_items.or(align_items),
            gap: other.gap.or(gap),
            padding: padding.merge(other.padding),
            margin: margin.merge(other.margin),
            width: other.width.or(width),
            height: other.height.or(height),
            flex: other.flex.or(flex),
            background_color: other.background_color.or(background_color),
            background_gradient: other.background_gradient.or(background_gradient),
            border_radius: other.border_radius.or(border_radius),
            border_width: other.border_width.or(border_width),
            border_color: other.border_color.or(border_color),
            opacity: other.opacity.or(opacity),
            position: other.position.or(position),
            top: other.top.or(top),
            left: other.left.or(left),
            right: other.right.or(right),
            bottom: other.bottom.or(bottom),
            flex_wrap: other.flex_wrap.or(flex_wrap),
            align_self: other.align_self.or(align_self),
            flex_grow: other.flex_grow.or(flex_grow),
            flex_shrink: other.flex_shrink.or(flex_shrink),
            flex_basis: other.flex_basis.or(flex_basis),
            min_width: other.min_width.or(min_width),
            max_width: other.max_width.or(max_width),
            min_height: other.min_height.or(min_height),
            max_height: other.max_height.or(max_height),
            aspect_ratio: other.aspect_ratio.or(aspect_ratio),
            overflow: other.overflow.or(overflow),
            border_top_left_radius: other.border_top_left_radius.or(if clear_radius {
                None
            } else {
                border_top_left_radius
            }),
            border_top_right_radius: other.border_top_right_radius.or(if clear_radius {
                None
            } else {
                border_top_right_radius
            }),
            border_bottom_right_radius: other.border_bottom_right_radius.or(if clear_radius {
                None
            } else {
                border_bottom_right_radius
            }),
            border_bottom_left_radius: other.border_bottom_left_radius.or(if clear_radius {
                None
            } else {
                border_bottom_left_radius
            }),
            border_top_width: other.border_top_width.or(if clear_bw {
                None
            } else {
                border_top_width
            }),
            border_right_width: other.border_right_width.or(if clear_bw {
                None
            } else {
                border_right_width
            }),
            border_bottom_width: other.border_bottom_width.or(if clear_bw {
                None
            } else {
                border_bottom_width
            }),
            border_left_width: other.border_left_width.or(if clear_bw {
                None
            } else {
                border_left_width
            }),
            border_top_color: other.border_top_color.or(if clear_bc {
                None
            } else {
                border_top_color
            }),
            border_right_color: other.border_right_color.or(if clear_bc {
                None
            } else {
                border_right_color
            }),
            border_bottom_color: other.border_bottom_color.or(if clear_bc {
                None
            } else {
                border_bottom_color
            }),
            border_left_color: other.border_left_color.or(if clear_bc {
                None
            } else {
                border_left_color
            }),
            shadow_color: other.shadow_color.or(shadow_color),
            shadow_offset: other.shadow_offset.or(shadow_offset),
            shadow_opacity: other.shadow_opacity.or(shadow_opacity),
            shadow_radius: other.shadow_radius.or(shadow_radius),
            elevation: other.elevation.or(elevation),
            transform: other.transform.or(transform),
            z_index: other.z_index.or(z_index),
            color: other.color.or(color),
            font_size: other.font_size.or(font_size),
            font_weight: other.font_weight.or(font_weight),
            text_align: other.text_align.or(text_align),
            font_family: other.font_family.or(font_family),
            font_style: other.font_style.or(font_style),
            letter_spacing: other.letter_spacing.or(letter_spacing),
            line_height: other.line_height.or(line_height),
            text_decoration_line: other.text_decoration_line.or(text_decoration_line),
            text_decoration_color: other.text_decoration_color.or(text_decoration_color),
            text_decoration_style: other.text_decoration_style.or(text_decoration_style),
            text_transform: other.text_transform.or(text_transform),
            text_shadow_color: other.text_shadow_color.or(text_shadow_color),
            text_shadow_offset: other.text_shadow_offset.or(text_shadow_offset),
            text_shadow_radius: other.text_shadow_radius.or(text_shadow_radius),
            max_font_size_multiplier: other.max_font_size_multiplier.or(max_font_size_multiplier),
        }
    }
}

impl<S: IntoStyle> FromIterator<S> for Style {
    fn from_iter<I: IntoIterator<Item = S>>(iter: I) -> Style {
        iter.into_iter().fold(Style::new(), Style::merge)
    }
}

/// What [`View::style`] and [`Style::merge`] accept: a [`Style`], an
/// `Option<Style>`, or an array, slice, `Vec` or tuple of up to six styles
/// (use an array or `Vec` for more than six). Entries are merged left to right
/// so later styles override earlier ones.
pub trait IntoStyle {
    fn into_style(self) -> Style;
}

impl IntoStyle for Style {
    fn into_style(self) -> Style {
        self
    }
}

impl IntoStyle for &Style {
    fn into_style(self) -> Style {
        *self
    }
}

impl<S: IntoStyle> IntoStyle for Option<S> {
    fn into_style(self) -> Style {
        match self {
            Some(s) => s.into_style(),
            None => Style::new(),
        }
    }
}

impl<S: IntoStyle, const N: usize> IntoStyle for [S; N] {
    fn into_style(self) -> Style {
        self.into_iter().collect()
    }
}

impl<S: Clone + IntoStyle, const N: usize> IntoStyle for &[S; N] {
    fn into_style(self) -> Style {
        self.iter().cloned().collect()
    }
}

impl<S: Clone + IntoStyle> IntoStyle for &[S] {
    fn into_style(self) -> Style {
        self.iter().cloned().collect()
    }
}

impl<S: IntoStyle> IntoStyle for Vec<S> {
    fn into_style(self) -> Style {
        self.into_iter().collect()
    }
}

macro_rules! impl_into_style_tuples {
    ($(($($t:ident),+)),* $(,)?) => {$(
        impl<$($t: IntoStyle),+> IntoStyle for ($($t,)+) {
            #[allow(non_snake_case)]
            fn into_style(self) -> Style {
                let ($($t,)+) = self;
                let mut out = Style::new();
                $(out = out.merge($t);)+
                out
            }
        }
    )*};
}

impl_into_style_tuples!(
    (A, B),
    (A, B, C),
    (A, B, C, D),
    (A, B, C, D, E),
    (A, B, C, D, E, F),
);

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
    width: width = impl IntoDimension => IntoDimension::into_dimension;
    height: height = impl IntoDimension => IntoDimension::into_dimension;
    flex: flex = impl IntoDp => IntoDp::into_dp;
    background_color: background_color = Color => |v| v;
    /// A linear gradient over the background color.
    background_gradient: background_gradient = StyleGradient => |v| v;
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
    top: top = impl IntoDimension => IntoDimension::into_dimension;
    left: left = impl IntoDimension => IntoDimension::into_dimension;
    right: right = impl IntoDimension => IntoDimension::into_dimension;
    bottom: bottom = impl IntoDimension => IntoDimension::into_dimension;
    flex_wrap: flex_wrap = FlexWrap => |v| v;
    align_self: align_self = AlignSelf => |v| v;
    flex_grow: flex_grow = f32 => |v| v;
    flex_shrink: flex_shrink = f32 => |v| v;
    flex_basis: flex_basis = impl IntoDimension => IntoDimension::into_dimension;
    min_width: min_width = impl IntoDimension => IntoDimension::into_dimension;
    max_width: max_width = impl IntoDimension => IntoDimension::into_dimension;
    min_height: min_height = impl IntoDimension => IntoDimension::into_dimension;
    max_height: max_height = impl IntoDimension => IntoDimension::into_dimension;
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
    /// The most the system text size may enlarge the text: `1.0` keeps it
    /// at its size.
    max_font_size_multiplier: max_font_size_multiplier = f32 => |v| v;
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

    fn has_size_limits(&self) -> bool {
        self.min_width.is_some()
            || self.max_width.is_some()
            || self.min_height.is_some()
            || self.max_height.is_some()
    }

    fn is_absolute(&self) -> bool {
        self.position == Some(Position::Absolute)
    }
}

/// Accumulates merged text styles from one or more [`TextStyle`] / [`Style`]
/// entries so `line_height` resolves against the final `font_size` and
/// `text_transform` runs once with the final transform.
#[doc(hidden)]
#[derive(Default)]
pub struct TextStyleAcc {
    style: TextStyle,
    line_height: Option<f32>,
    align: Option<TextAlign>,
    transform: Option<TextTransform>,
}

impl TextStyleAcc {
    fn apply_text_style(&mut self, ts: TextStyle) {
        if ts.height.is_some() {
            self.line_height = None;
        }
        self.style = self.style.merge(&ts);
    }

    fn apply_style(&mut self, s: Style) {
        let style = &mut self.style;
        style.color = s.color.or(style.color);
        style.font_size = s.font_size.or(style.font_size);
        style.font_weight = s.font_weight.or(style.font_weight);
        style.font_style = s.font_style.or(style.font_style);
        style.letter_spacing = s.letter_spacing.or(style.letter_spacing);
        style.decoration = s.text_decoration_line.or(style.decoration);
        style.decoration_color = s.text_decoration_color.or(style.decoration_color);
        style.decoration_style = s.text_decoration_style.or(style.decoration_style);
        style.max_font_scale = s.max_font_size_multiplier.or(style.max_font_scale);
        if s.text_shadow_color.is_some()
            || s.text_shadow_offset.is_some()
            || s.text_shadow_radius.is_some()
        {
            let base = style.shadow.unwrap_or_default();
            style.shadow = Some(TextShadow {
                color: s.text_shadow_color.unwrap_or(base.color),
                offset: s.text_shadow_offset.unwrap_or(base.offset),
                blur_radius: s.text_shadow_radius.unwrap_or(base.blur_radius),
            });
        }
        if let Some(family) = s.font_family {
            style.font_family = Some(family.to_string());
        }
        if let Some(line) = s.line_height {
            self.line_height = Some(line);
            style.height = None;
        }
        if let Some(align) = s.text_align {
            self.align = Some(align);
        }
        if let Some(transform) = s.text_transform {
            self.transform = Some(transform);
        }
    }

    fn finish(self, layout: &mut TextLayout) {
        layout.style = layout.style.merge(&self.style);
        if let Some(line) = self.line_height {
            // TextStyle's height is a multiple of the font size.
            let size = layout
                .style
                .font_size
                .unwrap_or(crate::text::DEFAULT_FONT_SIZE);
            layout.style.height = Some(line / size);
        }
        if let Some(align) = self.align {
            layout.align = align;
        }
        if let Some(t) = self.transform.filter(|t| *t != TextTransform::None) {
            for run in &mut layout.runs {
                run.text = t.apply(&run.text);
            }
        }
    }
}

/// What `Text::style`, `TextField::style` and `TextInput::style` accept: a
/// [`TextStyle`], a [`Style`] (whose text properties apply), an `Option`, or
/// an array, slice, `Vec` or tuple of up to six styles (use an array or `Vec`
/// for more than six), merged left to right.
pub trait TextStyleSource {
    #[doc(hidden)]
    fn apply_acc(self, acc: &mut TextStyleAcc);

    #[doc(hidden)]
    fn apply_to(self, layout: &mut TextLayout)
    where
        Self: Sized,
    {
        let mut acc = TextStyleAcc::default();
        self.apply_acc(&mut acc);
        acc.finish(layout);
    }
}

impl TextStyleSource for TextStyle {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        acc.apply_text_style(self);
    }
}

impl TextStyleSource for &TextStyle {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        acc.apply_text_style(self.clone());
    }
}

impl TextStyleSource for Style {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        acc.apply_style(self);
    }
}

impl TextStyleSource for &Style {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        acc.apply_style(*self);
    }
}

impl<T: TextStyleSource> TextStyleSource for Option<T> {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        if let Some(s) = self {
            s.apply_acc(acc);
        }
    }
}

impl<T: TextStyleSource, const N: usize> TextStyleSource for [T; N] {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        for s in self {
            s.apply_acc(acc);
        }
    }
}

impl<T: Clone + TextStyleSource, const N: usize> TextStyleSource for &[T; N] {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        for s in self {
            s.clone().apply_acc(acc);
        }
    }
}

impl<T: Clone + TextStyleSource> TextStyleSource for &[T] {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        for s in self {
            s.clone().apply_acc(acc);
        }
    }
}

impl<T: TextStyleSource> TextStyleSource for Vec<T> {
    fn apply_acc(self, acc: &mut TextStyleAcc) {
        for s in self {
            s.apply_acc(acc);
        }
    }
}

macro_rules! impl_text_style_source_tuples {
    ($(($($t:ident),+)),* $(,)?) => {$(
        impl<$($t: TextStyleSource),+> TextStyleSource for ($($t,)+) {
            #[allow(non_snake_case)]
            fn apply_acc(self, acc: &mut TextStyleAcc) {
                let ($($t,)+) = self;
                $($t.apply_acc(acc);)+
            }
        }
    )*};
}

impl_text_style_source_tuples!(
    (A, B),
    (A, B, C),
    (A, B, C, D),
    (A, B, C, D, E),
    (A, B, C, D, E, F),
);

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

    /// The view's style: a [`Style`], an `Option<Style>`, or an array, slice,
    /// `Vec` or tuple of up to six styles (anything implementing [`IntoStyle`];
    /// use an array or `Vec` for more than six), merged left to right.
    pub fn style(mut self, style: impl IntoStyle) -> Self {
        self.style = style.into_style();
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
            || s.background_gradient.is_some()
            || radius.is_some()
            || border.is_some()
            || !shadows.is_empty();
        let has_limits = s.has_size_limits();
        if decorated
            || (s.padding.is_set() && !padding_inside)
            || s.width.is_some()
            || s.height.is_some()
            || has_limits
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
                if let Some(g) = s.background_gradient {
                    d = d.gradient(LinearGradient::from(g));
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
            w = c.child(w).into();
            if let Some(l) = layout_mut(&mut w) {
                if has_limits {
                    l.min_size = [s.min_width, s.min_height];
                    l.max_size = [s.max_width, s.max_height];
                }
                if let Some(ratio) = s.aspect_ratio {
                    l.aspect_ratio = Some(ratio);
                }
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
pub struct TextInput {
    field: TextField,
    placeholder: Option<String>,
    placeholder_color: Option<Color>,
}

impl TextInput {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        TextInput {
            field: TextField::new(),
            placeholder: None,
            placeholder_color: None,
        }
    }

    pub fn value(self, value: impl Into<String>) -> Self {
        self.map(|f| f.value(value))
    }

    /// Called with the new text on every edit (`TextField::on_changed`).
    pub fn on_change_text<M>(self, handler: impl IntoEventHandler<String, M>) -> Self {
        self.map(|f| f.on_changed(handler))
    }

    /// Called when the user submits from the keyboard (`on_submitted`).
    pub fn on_submit_editing<M>(self, handler: impl IntoEventHandler<String, M>) -> Self {
        self.map(|f| f.on_submitted(handler))
    }

    /// Shown while the field is empty (`hint_text`).
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Some(text.into());
        self.decorate()
    }

    /// The text's font and color (`TextField::style`): a [`Style`]'s
    /// `font_family`, `font_size`, `font_weight`, `font_style`, `color` and
    /// `letter_spacing`, a [`TextStyle`](crate::TextStyle), or an array,
    /// slice, `Vec`, `Option` or tuple of up to six styles (use an array or
    /// `Vec` for more), merged left to right.
    ///
    /// Calling `style` more than once merges into the existing style: earlier
    /// fields stay wherever the later style leaves them unset.
    pub fn style(self, style: impl TextStyleSource) -> Self {
        self.map(|f| f.style(style))
    }

    /// The placeholder's color (`hint_style`'s color).
    pub fn placeholder_text_color(mut self, color: Color) -> Self {
        self.placeholder_color = Some(color);
        self.decorate()
    }

    /// The field's decoration from the placeholder and its color.
    fn decorate(mut self) -> Self {
        let mut decoration = InputDecoration::new();
        decoration.hint_text = self.placeholder.clone();
        decoration.hint_style = self.placeholder_color.map(|c| TextStyle::new().color(c));
        self.field = self.field.decoration(decoration);
        self
    }

    fn map(mut self, f: impl FnOnce(TextField) -> TextField) -> Self {
        self.field = f(self.field);
        self
    }

    /// Hides the text, for passwords (`obscure_text`).
    pub fn secure_text_entry(self, secure: bool) -> Self {
        self.map(|f| f.obscure_text(secure))
    }

    pub fn keyboard_type(self, kind: TextInputType) -> Self {
        self.map(|f| f.keyboard_type(kind))
    }

    /// The keyboard's action button (`text_input_action`).
    pub fn return_key_type(self, action: TextInputAction) -> Self {
        self.map(|f| f.text_input_action(action))
    }

    /// Whether the text can be edited (`enabled`).
    pub fn editable(self, editable: bool) -> Self {
        self.map(|f| f.enabled(editable))
    }

    /// Lines shown before the field scrolls (`max_lines`; Android only).
    pub fn number_of_lines(self, lines: u32) -> Self {
        self.map(|f| f.max_lines(lines))
    }

    /// Key for list diffing.
    pub fn key(self, key: impl fmt::Display) -> Self {
        self.map(|f| f.key(key))
    }
}

impl From<TextInput> for Widget {
    fn from(t: TextInput) -> Widget {
        t.field.into()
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
