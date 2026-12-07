//! Visual styling types with Flutter's names.

use std::fmt;

use crate::decoration::BoxDecoration;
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
}

impl StyleProp {
    /// Identifies the variant (for diffing).
    pub(crate) fn slot(&self) -> u8 {
        match self {
            StyleProp::Background(_) => 0,
            StyleProp::Opacity(_) => 1,
            StyleProp::Clip(_) => 2,
            StyleProp::Decoration(_) => 3,
        }
    }

    /// The value that restores the native default for `self`'s variant.
    pub(crate) fn reset(&self) -> StyleProp {
        match self {
            StyleProp::Background(_) => StyleProp::Background(Colors::TRANSPARENT),
            StyleProp::Opacity(_) => StyleProp::Opacity(1.0),
            StyleProp::Clip(_) => StyleProp::Clip(None),
            StyleProp::Decoration(_) => StyleProp::Decoration(BoxDecoration::default()),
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
        }
    }
}
