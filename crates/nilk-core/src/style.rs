//! Visual styling types with Flutter's names.

use std::fmt;

use crate::decoration::{BoxDecoration, Gradient};
use crate::layout::IntoDp;

/// An sRGB color with alpha, stored as `0xAARRGGBB` (like Flutter's
/// `Color(0xFF2196F3)`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
    /// From `0xAARRGGBB`.
    pub const fn new(argb: u32) -> Color {
        Color(argb)
    }

    /// From red, green and blue (0-255) and opacity (0.0-1.0).
    pub fn from_rgba(r: u8, g: u8, b: u8, opacity: f32) -> Color {
        let a = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
        Color(a << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    /// From alpha, red, green and blue (0-255).
    pub const fn from_argb(a: u8, r: u8, g: u8, b: u8) -> Color {
        Color((a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    /// Parses `"#RGB"`, `"#RRGGBB"` or `"#AARRGGBB"` (the `#` is optional).
    ///
    /// # Panics
    /// On anything else; use [`Color::try_hex`] for untrusted input.
    pub fn hex(s: &str) -> Color {
        Color::try_hex(s).unwrap_or_else(|| panic!("invalid hex color {s:?}"))
    }

    pub fn try_hex(s: &str) -> Option<Color> {
        let s = s.strip_prefix('#').unwrap_or(s);
        let v = u32::from_str_radix(s, 16).ok()?;
        match s.len() {
            3 => {
                let (r, g, b) = ((v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF);
                Some(Color::from_argb(
                    0xFF,
                    (r * 17) as u8,
                    (g * 17) as u8,
                    (b * 17) as u8,
                ))
            }
            6 => Some(Color(0xFF00_0000 | v)),
            8 => Some(Color(v)),
            _ => None,
        }
    }

    pub const fn alpha(self) -> u8 {
        (self.0 >> 24) as u8
    }
    pub const fn red(self) -> u8 {
        (self.0 >> 16) as u8
    }
    pub const fn green(self) -> u8 {
        (self.0 >> 8) as u8
    }
    pub const fn blue(self) -> u8 {
        self.0 as u8
    }

    /// The same color with opacity `opacity` (0.0-1.0).
    pub fn with_opacity(self, opacity: f32) -> Color {
        Color::from_rgba(self.red(), self.green(), self.blue(), opacity)
    }
}

impl fmt::Debug for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:08X}", self.0)
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// Named colors (the values of Flutter's primary palette).
pub struct Colors;

impl Colors {
    pub const TRANSPARENT: Color = Color(0x0000_0000);
    pub const BLACK: Color = Color(0xFF00_0000);
    pub const WHITE: Color = Color(0xFFFF_FFFF);
    pub const RED: Color = Color(0xFFF4_4336);
    pub const PINK: Color = Color(0xFFE9_1E63);
    pub const PURPLE: Color = Color(0xFF9C_27B0);
    pub const INDIGO: Color = Color(0xFF3F_51B5);
    pub const BLUE: Color = Color(0xFF21_96F3);
    pub const CYAN: Color = Color(0xFF00_BCD4);
    pub const TEAL: Color = Color(0xFF00_9688);
    pub const GREEN: Color = Color(0xFF4C_AF50);
    pub const LIME: Color = Color(0xFFCD_DC39);
    pub const YELLOW: Color = Color(0xFFFF_EB3B);
    pub const AMBER: Color = Color(0xFFFF_C107);
    pub const ORANGE: Color = Color(0xFFFF_9800);
    pub const BROWN: Color = Color(0xFF79_5548);
    pub const GREY: Color = Color(0xFF9E_9E9E);
}

/// Corner radii of a rounded rectangle, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BorderRadius {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl BorderRadius {
    pub const ZERO: BorderRadius = BorderRadius {
        top_left: 0.0,
        top_right: 0.0,
        bottom_right: 0.0,
        bottom_left: 0.0,
    };

    /// The same radius on every corner.
    pub fn circular(radius: impl IntoDp) -> BorderRadius {
        let r = radius.into_dp();
        BorderRadius::only(r, r, r, r)
    }

    /// Each corner given explicitly, clockwise from the top left.
    pub fn only(
        top_left: impl IntoDp,
        top_right: impl IntoDp,
        bottom_right: impl IntoDp,
        bottom_left: impl IntoDp,
    ) -> BorderRadius {
        BorderRadius {
            top_left: top_left.into_dp(),
            top_right: top_right.into_dp(),
            bottom_right: bottom_right.into_dp(),
            bottom_left: bottom_left.into_dp(),
        }
    }

    /// Whether all four corners have the same radius.
    pub fn is_uniform(&self) -> bool {
        self.top_left == self.top_right
            && self.top_left == self.bottom_right
            && self.top_left == self.bottom_left
    }

    /// The largest corner radius.
    pub fn max(&self) -> f32 {
        self.top_left
            .max(self.top_right)
            .max(self.bottom_right)
            .max(self.bottom_left)
    }
}

impl fmt::Display for BorderRadius {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_uniform() {
            write!(f, "{}", self.top_left)
        } else {
            write!(
                f,
                "{},{},{},{}",
                self.top_left, self.top_right, self.bottom_right, self.bottom_left
            )
        }
    }
}

/// Where a view is drawn relative to its laid-out place: moved, scaled and
/// rotated around its centre, in that order. Layout doesn't see it:
/// siblings stay where they are, as in React Native and Flutter's
/// `ViewTransform`.
///
/// `ViewTransform::new().rotate(45).scale(1.5)`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewTransform {
    /// In logical pixels.
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    /// Clockwise, in degrees.
    pub rotate: f32,
    /// Around the horizontal axis (3D), in degrees.
    pub rotate_x: f32,
    /// Around the vertical axis (3D), in degrees.
    pub rotate_y: f32,
}

impl Default for ViewTransform {
    fn default() -> Self {
        ViewTransform::IDENTITY
    }
}

impl ViewTransform {
    /// No change.
    pub const IDENTITY: ViewTransform = ViewTransform {
        translate_x: 0.0,
        translate_y: 0.0,
        scale_x: 1.0,
        scale_y: 1.0,
        rotate: 0.0,
        rotate_x: 0.0,
        rotate_y: 0.0,
    };

    pub fn new() -> ViewTransform {
        ViewTransform::IDENTITY
    }

    pub fn translate(mut self, x: impl IntoDp, y: impl IntoDp) -> Self {
        self.translate_x = x.into_dp();
        self.translate_y = y.into_dp();
        self
    }

    pub fn translate_x(mut self, x: impl IntoDp) -> Self {
        self.translate_x = x.into_dp();
        self
    }

    pub fn translate_y(mut self, y: impl IntoDp) -> Self {
        self.translate_y = y.into_dp();
        self
    }

    /// The same scale both ways.
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale_x = scale;
        self.scale_y = scale;
        self
    }

    pub fn scale_x(mut self, scale: f32) -> Self {
        self.scale_x = scale;
        self
    }

    pub fn scale_y(mut self, scale: f32) -> Self {
        self.scale_y = scale;
        self
    }

    /// Clockwise, in degrees.
    pub fn rotate(mut self, degrees: impl IntoDp) -> Self {
        self.rotate = degrees.into_dp();
        self
    }

    /// Around the horizontal axis, in degrees (a 3D tilt).
    pub fn rotate_x(mut self, degrees: impl IntoDp) -> Self {
        self.rotate_x = degrees.into_dp();
        self
    }

    /// Around the vertical axis, in degrees (a 3D turn).
    pub fn rotate_y(mut self, degrees: impl IntoDp) -> Self {
        self.rotate_y = degrees.into_dp();
        self
    }

    pub fn is_identity(&self) -> bool {
        *self == ViewTransform::IDENTITY
    }

    /// The seven numbers, in field order (for encoding).
    pub(crate) fn values(&self) -> [f32; 7] {
        [
            self.translate_x,
            self.translate_y,
            self.scale_x,
            self.scale_y,
            self.rotate,
            self.rotate_x,
            self.rotate_y,
        ]
    }

    pub(crate) fn from_values(v: [f32; 7]) -> ViewTransform {
        ViewTransform {
            translate_x: v[0],
            translate_y: v[1],
            scale_x: v[2],
            scale_y: v[3],
            rotate: v[4],
            rotate_x: v[5],
            rotate_y: v[6],
        }
    }
}

impl fmt::Display for ViewTransform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if self.translate_x != 0.0 || self.translate_y != 0.0 {
            parts.push(format!(
                "translate({},{})",
                self.translate_x, self.translate_y
            ));
        }
        if self.scale_x != 1.0 || self.scale_y != 1.0 {
            parts.push(format!("scale({},{})", self.scale_x, self.scale_y));
        }
        for (name, v) in [
            ("rotate", self.rotate),
            ("rotate_x", self.rotate_x),
            ("rotate_y", self.rotate_y),
        ] {
            if v != 0.0 {
                parts.push(format!("{name}({v})"));
            }
        }
        if parts.is_empty() {
            write!(f, "none")
        } else {
            write!(f, "{}", parts.join(" "))
        }
    }
}

/// One step of a [`ShapePath`]; points are fractions of the box (0.0-1.0,
/// from the top left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathVerb {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    /// Control point, then end point.
    QuadTo(f32, f32, f32, f32),
    /// Two control points, then end point.
    CubicTo(f32, f32, f32, f32, f32, f32),
    Close,
}

/// An outline in fractions of a box (0.0-1.0 across and down), so it scales
/// with the box: for [`ClipPath`](crate::ClipPath).
///
/// ```text
/// // A triangle pointing up.
/// ShapePath::new().move_to(0.5, 0.0).line_to(1.0, 1.0).line_to(0.0, 1.0).close()
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapePath {
    pub verbs: Vec<PathVerb>,
}

impl ShapePath {
    pub fn new() -> ShapePath {
        ShapePath::default()
    }

    pub fn move_to(mut self, x: f32, y: f32) -> Self {
        self.verbs.push(PathVerb::MoveTo(x, y));
        self
    }

    pub fn line_to(mut self, x: f32, y: f32) -> Self {
        self.verbs.push(PathVerb::LineTo(x, y));
        self
    }

    pub fn quad_to(mut self, cx: f32, cy: f32, x: f32, y: f32) -> Self {
        self.verbs.push(PathVerb::QuadTo(cx, cy, x, y));
        self
    }

    pub fn cubic_to(mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) -> Self {
        self.verbs.push(PathVerb::CubicTo(c1x, c1y, c2x, c2y, x, y));
        self
    }

    pub fn close(mut self) -> Self {
        self.verbs.push(PathVerb::Close);
        self
    }
}

impl fmt::Display for ShapePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "path(")?;
        for (i, v) in self.verbs.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            match v {
                PathVerb::MoveTo(x, y) => write!(f, "M{x},{y}")?,
                PathVerb::LineTo(x, y) => write!(f, "L{x},{y}")?,
                PathVerb::QuadTo(a, b, x, y) => write!(f, "Q{a},{b},{x},{y}")?,
                PathVerb::CubicTo(a, b, c, d, x, y) => write!(f, "C{a},{b},{c},{d},{x},{y}")?,
                PathVerb::Close => f.write_str("Z")?,
            }
        }
        f.write_str(")")
    }
}

/// How a color is combined with what is under it (Flutter's `BlendMode`,
/// with the same names and order as Android's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    Clear,
    Src,
    Dst,
    SrcOver,
    DstOver,
    #[default]
    SrcIn,
    DstIn,
    SrcOut,
    DstOut,
    SrcATop,
    DstATop,
    Xor,
    Plus,
    Modulate,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Multiply,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

/// A change to every pixel's color, for [`ColorFiltered`](crate::ColorFiltered).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorFilter {
    /// The color blended over each pixel with the mode (the color as the
    /// source, the pixel as the destination).
    Mode(Color, BlendMode),
    /// A 5x4 matrix, row by row: each output channel (R, G, B, A) is the
    /// dot product of its row with (R, G, B, A, 1), channels 0-255.
    Matrix([f32; 20]),
}

impl ColorFilter {
    pub fn mode(color: Color, mode: BlendMode) -> ColorFilter {
        ColorFilter::Mode(color, mode)
    }

    pub fn matrix(m: [f32; 20]) -> ColorFilter {
        ColorFilter::Matrix(m)
    }

    /// Shades of grey, by luminance.
    pub fn grayscale() -> ColorFilter {
        let (r, g, b) = (0.2126, 0.7152, 0.0722);
        ColorFilter::Matrix([
            r, g, b, 0.0, 0.0, //
            r, g, b, 0.0, 0.0, //
            r, g, b, 0.0, 0.0, //
            0.0, 0.0, 0.0, 1.0, 0.0,
        ])
    }
}

impl fmt::Display for ColorFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColorFilter::Mode(c, m) => write!(f, "mode({c} {m:?})"),
            ColorFilter::Matrix(m) => write!(f, "matrix({m:?})"),
        }
    }
}

/// A clip other than a rounded rectangle.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipShape {
    /// The ellipse filling the box.
    Oval,
    /// A path in fractions of the box; an empty one is the whole box.
    Path(ShapePath),
}

impl fmt::Display for ClipShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClipShape::Oval => f.write_str("oval"),
            ClipShape::Path(p) => p.fmt(f),
        }
    }
}

/// One visual property of a native view, sent with
/// [`Backend::set_style_prop`](crate::Backend::set_style_prop). Each variant
/// is diffed separately, so changing one sends only that one.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum StyleProp {
    /// Fill color. `Colors::TRANSPARENT` removes it.
    Background(Color),
    /// Opacity of the view and its children, 0.0-1.0 (default 1.0).
    Opacity(f32),
    /// Clip the view's children to its bounds with these corner radii;
    /// `None` (the default) does not clip.
    Clip(Option<BorderRadius>),
    /// Painted under the view's children, replacing `Background`; an empty
    /// decoration paints nothing.
    Decoration(BoxDecoration),
    /// Moves, scales and rotates the view as drawn (not its layout).
    Transform(ViewTransform),
    /// Drawing order among siblings: higher draws on top (default 0;
    /// siblings with the same value keep their order).
    ZIndex(i32),
    /// Clip the view and its children to an oval or a path; `None` (the
    /// default) does not clip.
    ClipShape(Option<ClipShape>),
    /// Shows the view and its children only where the gradient is opaque
    /// (Flutter's `ShaderMask` with `BlendMode.dstIn`); `None` (the
    /// default) shows all of it.
    ShaderMask(Option<Gradient>),
    /// Changes the colors of the view and its children (not drawn on iOS
    /// yet); `None` (the default) leaves them.
    ColorFilter(Option<ColorFilter>),
}

impl StyleProp {
    /// Identifies the variant (for diffing).
    pub(crate) fn slot(&self) -> u8 {
        match self {
            StyleProp::Background(_) => 0,
            StyleProp::Opacity(_) => 1,
            StyleProp::Clip(_) => 2,
            StyleProp::Decoration(_) => 3,
            StyleProp::Transform(_) => 4,
            StyleProp::ZIndex(_) => 5,
            StyleProp::ClipShape(_) => 6,
            StyleProp::ShaderMask(_) => 7,
            StyleProp::ColorFilter(_) => 8,
        }
    }

    /// The value that restores the native default for `self`'s variant.
    pub(crate) fn reset(&self) -> StyleProp {
        match self {
            StyleProp::Background(_) => StyleProp::Background(Colors::TRANSPARENT),
            StyleProp::Opacity(_) => StyleProp::Opacity(1.0),
            StyleProp::Clip(_) => StyleProp::Clip(None),
            StyleProp::Decoration(_) => StyleProp::Decoration(BoxDecoration::default()),
            StyleProp::Transform(_) => StyleProp::Transform(ViewTransform::IDENTITY),
            StyleProp::ZIndex(_) => StyleProp::ZIndex(0),
            StyleProp::ClipShape(_) => StyleProp::ClipShape(None),
            StyleProp::ShaderMask(_) => StyleProp::ShaderMask(None),
            StyleProp::ColorFilter(_) => StyleProp::ColorFilter(None),
        }
    }
}

impl fmt::Display for StyleProp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StyleProp::Background(c) => write!(f, "background={c}"),
            StyleProp::Opacity(o) => write!(f, "opacity={o}"),
            StyleProp::Clip(Some(r)) => write!(f, "clip={r}"),
            StyleProp::Clip(None) => write!(f, "clip=none"),
            StyleProp::Decoration(d) => write!(f, "decoration={d}"),
            StyleProp::Transform(t) => write!(f, "transform={t}"),
            StyleProp::ZIndex(z) => write!(f, "z_index={z}"),
            StyleProp::ClipShape(Some(s)) => write!(f, "clip_shape={s}"),
            StyleProp::ClipShape(None) => write!(f, "clip_shape=none"),
            StyleProp::ShaderMask(Some(g)) => write!(f, "shader_mask={g}"),
            StyleProp::ShaderMask(None) => write!(f, "shader_mask=none"),
            StyleProp::ColorFilter(Some(c)) => write!(f, "color_filter={c}"),
            StyleProp::ColorFilter(None) => write!(f, "color_filter=none"),
        }
    }
}
