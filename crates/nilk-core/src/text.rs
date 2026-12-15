//! Text styling with Flutter's names: [`TextStyle`], [`TextSpan`] and the
//! paragraph options of `Text`, and [`TextLayout`], what backends draw and
//! measure.

use std::fmt;
use std::hash::{Hash, Hasher};

use crate::decoration::Offset;
use crate::layout::IntoDp;
use crate::style::Color;
use crate::widget::Widget;

/// The font size of text with none set, in logical pixels.
pub const DEFAULT_FONT_SIZE: f32 = 16.0;

/// Thickness of a font, 100-900 (`FontWeight::W400` is normal).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontWeight(pub u16);

impl FontWeight {
    pub const W100: FontWeight = FontWeight(100);
    pub const W200: FontWeight = FontWeight(200);
    pub const W300: FontWeight = FontWeight(300);
    pub const W400: FontWeight = FontWeight(400);
    pub const W500: FontWeight = FontWeight(500);
    pub const W600: FontWeight = FontWeight(600);
    pub const W700: FontWeight = FontWeight(700);
    pub const W800: FontWeight = FontWeight(800);
    pub const W900: FontWeight = FontWeight(900);
    pub const NORMAL: FontWeight = FontWeight::W400;
    pub const BOLD: FontWeight = FontWeight::W700;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
}

/// A line drawn with the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextDecoration {
    #[default]
    None,
    Underline,
    LineThrough,
    /// Both lines (React Native's `'underline line-through'`).
    UnderlineLineThrough,
}

impl TextDecoration {
    pub fn underline(self) -> bool {
        matches!(
            self,
            TextDecoration::Underline | TextDecoration::UnderlineLineThrough
        )
    }

    pub fn line_through(self) -> bool {
        matches!(
            self,
            TextDecoration::LineThrough | TextDecoration::UnderlineLineThrough
        )
    }
}

/// How a [`TextDecoration`] line is drawn. Without a style it is solid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextDecorationStyle {
    #[default]
    Solid,
    Double,
    Dotted,
    Dashed,
    /// A wavy line. iOS has none: it draws a solid one.
    Wavy,
}

/// A shadow behind text (Flutter's `Shadow`, React Native's `textShadow*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextShadow {
    pub color: Color,
    /// In logical pixels; positive is right and down.
    pub offset: Offset,
    /// In logical pixels; 0 is a sharp copy of the text.
    pub blur_radius: f32,
}

impl Default for TextShadow {
    fn default() -> Self {
        TextShadow {
            color: Color(0x8000_0000),
            offset: Offset::ZERO,
            blur_radius: 0.0,
        }
    }
}

impl TextShadow {
    pub fn new() -> TextShadow {
        TextShadow::default()
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    pub fn offset(mut self, offset: Offset) -> Self {
        self.offset = offset;
        self
    }

    pub fn blur_radius(mut self, radius: impl IntoDp) -> Self {
        self.blur_radius = radius.into_dp();
        self
    }
}

impl fmt::Display for TextShadow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "shadow({} {},{} blur={})",
            self.color, self.offset.dx, self.offset.dy, self.blur_radius
        )
    }
}

/// Horizontal alignment of the lines within the text's box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Left,
    Right,
    Center,
    Justify,
    /// Left in left-to-right text.
    #[default]
    Start,
    End,
}

/// What happens to text that doesn't fit `max_lines` (or one line, when
/// `soft_wrap` is off).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextOverflow {
    /// Cut off at the box's edge.
    #[default]
    Clip,
    /// End with "…".
    Ellipsis,
    /// Drawn outside the box.
    Visible,
}

/// How wide a `Text` is when its lines wrap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextWidthBasis {
    /// As wide as the space it was given (Flutter's default).
    #[default]
    Parent,
    /// As wide as its widest line.
    LongestLine,
}

/// How text looks. Every field is optional: unset fields come from the
/// enclosing span or `Text`, and finally from the platform's default text
/// style (16 logical pixels, the theme's text color).
///
/// `TextStyle::new().font_size(20).font_weight(FontWeight::BOLD).color(Colors::BLUE)`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextStyle {
    pub color: Option<Color>,
    /// In logical pixels.
    pub font_size: Option<f32>,
    pub font_weight: Option<FontWeight>,
    pub font_style: Option<FontStyle>,
    /// Extra space between letters, in logical pixels.
    pub letter_spacing: Option<f32>,
    /// Line height as a multiple of the font size.
    pub height: Option<f32>,
    pub decoration: Option<TextDecoration>,
    /// A font family name; the system font when unset or unknown.
    pub font_family: Option<String>,
    /// Fallback families tried in order after `font_family`.
    pub font_family_fallback: Vec<String>,
    /// Extra space after each space character, in logical pixels.
    pub word_spacing: Option<f32>,
    /// The decoration's color; the text's color when unset.
    pub decoration_color: Option<Color>,
    pub decoration_style: Option<TextDecorationStyle>,
    /// One shadow: Android's text views draw no more.
    pub shadow: Option<TextShadow>,
    /// The most the system text size may enlarge this text, as a multiple
    /// of `font_size`: with `Some(1.5)`, a 16 px text grows to at most
    /// 24 px. `Some(1.0)` keeps it at its size. See
    /// [`use_text_scale`](crate::use_text_scale).
    pub max_font_scale: Option<f32>,
}

impl TextStyle {
    pub fn new() -> TextStyle {
        TextStyle::default()
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    pub fn font_size(mut self, size: impl IntoDp) -> Self {
        self.font_size = Some(size.into_dp());
        self
    }

    pub fn font_weight(mut self, weight: FontWeight) -> Self {
        self.font_weight = Some(weight);
        self
    }

    pub fn font_style(mut self, style: FontStyle) -> Self {
        self.font_style = Some(style);
        self
    }

    pub fn letter_spacing(mut self, spacing: impl IntoDp) -> Self {
        self.letter_spacing = Some(spacing.into_dp());
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn decoration(mut self, decoration: TextDecoration) -> Self {
        self.decoration = Some(decoration);
        self
    }

    pub fn font_family(mut self, family: impl Into<String>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    /// Set fallback font families tried in order when `font_family` is
    /// unavailable. Accepts any iterable of `Into<String>`.
    ///
    /// ```ignore
    /// TextStyle::new().font_family_fallback(["JetBrains Mono", "monospace"])
    /// ```
    pub fn font_family_fallback<I, S>(mut self, families: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.font_family_fallback = families.into_iter().map(Into::into).collect();
        self
    }

    pub fn word_spacing(mut self, spacing: impl IntoDp) -> Self {
        self.word_spacing = Some(spacing.into_dp());
        self
    }

    pub fn decoration_color(mut self, color: Color) -> Self {
        self.decoration_color = Some(color);
        self
    }

    pub fn decoration_style(mut self, style: TextDecorationStyle) -> Self {
        self.decoration_style = Some(style);
        self
    }

    /// Caps how much the system text size enlarges this text: `1.5`
    /// lets it grow to one and a half times its size, `1.0` not at all.
    /// For texts with no room to grow, like a badge or a tab label.
    /// Values that aren't positive numbers are ignored.
    pub fn max_font_scale(mut self, max: f32) -> Self {
        self.max_font_scale = Some(max);
        self
    }

    /// The scale this text is drawn at when the system text size is
    /// `system`: `system`, capped by [`max_font_scale`](Self::max_font_scale).
    pub fn font_scale(&self, system: f32) -> f32 {
        match self.max_font_scale {
            Some(max) if max.is_finite() && max > 0.0 => system.min(max),
            _ => system,
        }
    }

    pub fn shadow(mut self, shadow: TextShadow) -> Self {
        self.shadow = Some(shadow);
        self
    }

    /// `self` with the fields `other` sets replaced (Flutter's `merge`).
    pub fn merge(&self, other: &TextStyle) -> TextStyle {
        TextStyle {
            color: other.color.or(self.color),
            font_size: other.font_size.or(self.font_size),
            font_weight: other.font_weight.or(self.font_weight),
            font_style: other.font_style.or(self.font_style),
            letter_spacing: other.letter_spacing.or(self.letter_spacing),
            height: other.height.or(self.height),
            decoration: other.decoration.or(self.decoration),
            font_family: other
                .font_family
                .clone()
                .or_else(|| self.font_family.clone()),
            font_family_fallback: if other.font_family_fallback.is_empty() {
                self.font_family_fallback.clone()
            } else {
                other.font_family_fallback.clone()
            },
            word_spacing: other.word_spacing.or(self.word_spacing),
            decoration_color: other.decoration_color.or(self.decoration_color),
            decoration_style: other.decoration_style.or(self.decoration_style),
            shadow: other.shadow.or(self.shadow),
            max_font_scale: other.max_font_scale.or(self.max_font_scale),
        }
    }

    /// Whether no field is set.
    pub fn is_empty(&self) -> bool {
        *self == TextStyle::default()
    }
}

// Floats compare by value; Hash and Eq go by bit pattern, which agrees for
// everything but NaN and -0.0 (never meaningful here).
impl Eq for TextStyle {}

impl Hash for TextStyle {
    fn hash<H: Hasher>(&self, h: &mut H) {
        let bits = |v: Option<f32>| v.map(f32::to_bits);
        self.color.hash(h);
        bits(self.font_size).hash(h);
        self.font_weight.hash(h);
        self.font_style.hash(h);
        bits(self.letter_spacing).hash(h);
        bits(self.height).hash(h);
        self.decoration.hash(h);
        self.font_family.hash(h);
        self.font_family_fallback.hash(h);
        bits(self.word_spacing).hash(h);
        self.decoration_color.hash(h);
        self.decoration_style.hash(h);
        self.shadow
            .map(|s| {
                (
                    s.color,
                    s.offset.dx.to_bits(),
                    s.offset.dy.to_bits(),
                    s.blur_radius.to_bits(),
                )
            })
            .hash(h);
    }
}

impl fmt::Display for TextStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some(c) = self.color {
            parts.push(format!("color={c}"));
        }
        if let Some(s) = self.font_size {
            parts.push(format!("size={s}"));
        }
        if let Some(w) = self.font_weight {
            parts.push(format!("w{}", w.0));
        }
        if self.font_style == Some(FontStyle::Italic) {
            parts.push("italic".into());
        }
        if let Some(s) = self.letter_spacing {
            parts.push(format!("letter_spacing={s}"));
        }
        if let Some(h) = self.height {
            parts.push(format!("height={h}"));
        }
        match self.decoration {
            Some(TextDecoration::Underline) => parts.push("underline".into()),
            Some(TextDecoration::LineThrough) => parts.push("line_through".into()),
            Some(TextDecoration::UnderlineLineThrough) => {
                parts.push("underline+line_through".into())
            }
            _ => {}
        }
        if let Some(c) = self.decoration_color {
            parts.push(format!("decoration_color={c}"));
        }
        if let Some(s) = self.decoration_style {
            parts.push(format!("decoration_style={s:?}"));
        }
        if let Some(family) = &self.font_family {
            parts.push(format!("family={family:?}"));
        }
        if !self.font_family_fallback.is_empty() {
            parts.push(format!("fallback={:?}", self.font_family_fallback));
        }
        if let Some(s) = self.word_spacing {
            parts.push(format!("word_spacing={s}"));
        }
        if let Some(m) = self.max_font_scale {
            parts.push(format!("max_font_scale={m}"));
        }
        if let Some(s) = self.shadow {
            parts.push(s.to_string());
        }
        f.write_str(&parts.join(" "))
    }
}

/// A tree of styled text for `Text::rich`. Each span's style applies to its
/// own text and its children.
///
/// ```text
/// TextSpan::new().text("Hello ").children([
///     TextSpan::new().text("world").style(TextStyle::new().font_weight(FontWeight::BOLD)),
/// ])
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextSpan {
    text: Option<String>,
    style: TextStyle,
    children: Vec<TextSpan>,
}

impl TextSpan {
    pub fn new() -> TextSpan {
        TextSpan::default()
    }

    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    pub fn style(mut self, style: TextStyle) -> Self {
        self.style = style;
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = TextSpan>) -> Self {
        self.children = children.into_iter().collect();
        self
    }

    /// Appends the runs of this span and its children, in order.
    fn flatten(&self, inherited: &TextStyle, out: &mut Vec<TextRun>) {
        let style = inherited.merge(&self.style);
        if let Some(text) = &self.text {
            // Adjacent runs with the same style are one run.
            match out.last_mut() {
                Some(last) if last.style == style => last.text.push_str(text),
                _ => out.push(TextRun {
                    text: text.clone(),
                    style: style.clone(),
                }),
            }
        }
        for child in &self.children {
            child.flatten(&style, out);
        }
    }
}

impl From<&str> for TextSpan {
    fn from(text: &str) -> TextSpan {
        TextSpan::new().text(text)
    }
}

impl From<String> for TextSpan {
    fn from(text: String) -> TextSpan {
        TextSpan::new().text(text)
    }
}

/// Converts an item of a `ui!` children list: widgets into [`Widget`],
/// spans stay spans.
#[doc(hidden)]
pub trait UiNode {
    type Node;
    fn into_node(self) -> Self::Node;
}

impl<W: Into<Widget>> UiNode for W {
    type Node = Widget;
    fn into_node(self) -> Widget {
        self.into()
    }
}

// Not suggested in errors about widgets that don't convert.
#[diagnostic::do_not_recommend]
impl UiNode for TextSpan {
    type Node = TextSpan;
    fn into_node(self) -> TextSpan {
        self
    }
}

/// A run of text with one style, relative to the paragraph's
/// [`TextLayout::style`] (only what the spans set).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TextRun {
    pub text: String,
    pub style: TextStyle,
}

/// A paragraph as backends draw and measure it: styled runs plus
/// paragraph options.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TextLayout {
    /// The text, in runs. Plain text is one run with an empty style.
    pub runs: Vec<TextRun>,
    /// The style of the whole paragraph; runs override it.
    pub style: TextStyle,
    pub align: TextAlign,
    /// At most this many lines (`None`: no limit).
    pub max_lines: Option<u32>,
    pub overflow: TextOverflow,
    /// Whether lines wrap at the box's width (otherwise only at `\n`).
    pub soft_wrap: bool,
    pub width_basis: TextWidthBasis,
}

impl Default for TextLayout {
    fn default() -> Self {
        TextLayout {
            runs: Vec::new(),
            style: TextStyle::default(),
            align: TextAlign::default(),
            max_lines: None,
            overflow: TextOverflow::default(),
            soft_wrap: true,
            width_basis: TextWidthBasis::default(),
        }
    }
}

impl TextLayout {
    /// Unstyled text.
    pub fn new(text: impl Into<String>) -> TextLayout {
        TextLayout {
            runs: vec![TextRun {
                text: text.into(),
                style: TextStyle::default(),
            }],
            ..TextLayout::default()
        }
    }

    /// The runs of `span`.
    pub fn rich(span: &TextSpan) -> TextLayout {
        let mut runs = Vec::new();
        span.flatten(&TextStyle::default(), &mut runs);
        TextLayout {
            runs,
            ..TextLayout::default()
        }
    }

    /// All the text, without styling.
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// Whether this is unstyled text with default options, which backends
    /// receive with [`Backend::set_text`](crate::Backend::set_text).
    pub fn is_plain(&self) -> bool {
        self.runs.len() <= 1
            && self.runs.iter().all(|r| r.style.is_empty())
            && TextLayout {
                runs: Vec::new(),
                ..self.clone()
            } == TextLayout::default()
    }

    /// The effective style of `run`: the paragraph's style merged with
    /// the run's.
    pub fn run_style(&self, run: &TextRun) -> TextStyle {
        self.style.merge(&run.style)
    }
}

impl fmt::Display for TextLayout {
    /// `"Hello " "world" [w700] | style=[size=20] max_lines=2 ellipsis center`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let runs: Vec<String> = self
            .runs
            .iter()
            .map(|r| {
                if r.style.is_empty() {
                    format!("{:?}", r.text)
                } else {
                    format!("{:?} [{}]", r.text, r.style)
                }
            })
            .collect();
        f.write_str(&runs.join(" "))?;
        let mut opts = Vec::new();
        if !self.style.is_empty() {
            opts.push(format!("style=[{}]", self.style));
        }
        if let Some(n) = self.max_lines {
            opts.push(format!("max_lines={n}"));
        }
        match self.overflow {
            TextOverflow::Clip => {}
            TextOverflow::Ellipsis => opts.push("ellipsis".into()),
            TextOverflow::Visible => opts.push("visible".into()),
        }
        if self.align != TextAlign::Start {
            opts.push(format!("{:?}", self.align).to_lowercase());
        }
        if !self.soft_wrap {
            opts.push("no_wrap".into());
        }
        if self.width_basis == TextWidthBasis::LongestLine {
            opts.push("longest_line".into());
        }
        if !opts.is_empty() {
            write!(f, " | {}", opts.join(" "))?;
        }
        Ok(())
    }
}
