//! Box decoration with Flutter's names: [`BoxDecoration`], [`Border`],
//! [`BoxShadow`] and [`LinearGradient`].

use std::fmt;

use crate::layout::{Alignment, EdgeInsets, IntoDp};
use crate::style::{BorderRadius, Color, Colors};

/// A 2D offset in logical pixels (Flutter's `Offset`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Offset {
    pub dx: f32,
    pub dy: f32,
}

impl Offset {
    pub const ZERO: Offset = Offset { dx: 0.0, dy: 0.0 };

    pub fn new(dx: impl IntoDp, dy: impl IntoDp) -> Offset {
        Offset {
            dx: dx.into_dp(),
            dy: dy.into_dp(),
        }
    }
}

/// One side of a [`Border`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderSide {
    pub color: Color,
    /// In logical pixels; 0 draws nothing.
    pub width: f32,
}

impl BorderSide {
    /// No border.
    pub const NONE: BorderSide = BorderSide {
        color: Colors::BLACK,
        width: 0.0,
    };

    pub fn new(color: Color, width: impl IntoDp) -> BorderSide {
        BorderSide {
            color,
            width: width.into_dp(),
        }
    }
}

impl Default for BorderSide {
    /// Flutter's default side: black, 1 wide.
    fn default() -> Self {
        BorderSide {
            color: Colors::BLACK,
            width: 1.0,
        }
    }
}

/// A border of a box: one [`BorderSide`] per edge. Its widths inset the
/// box's child, like padding.
///
/// `Border::all(Colors::GREY, 1)`, `Border::new().bottom(BorderSide::new(c, 2))`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    pub top: BorderSide,
    pub right: BorderSide,
    pub bottom: BorderSide,
    pub left: BorderSide,
}

impl Default for Border {
    fn default() -> Self {
        Border::new()
    }
}

impl Border {
    /// No sides (add them with the setters).
    pub fn new() -> Border {
        Border {
            top: BorderSide::NONE,
            right: BorderSide::NONE,
            bottom: BorderSide::NONE,
            left: BorderSide::NONE,
        }
    }

    /// The same side on every edge.
    pub fn all(color: Color, width: impl IntoDp) -> Border {
        Border::from_side(BorderSide::new(color, width))
    }

    pub fn from_side(side: BorderSide) -> Border {
        Border {
            top: side,
            right: side,
            bottom: side,
            left: side,
        }
    }

    /// `vertical` on the left and right, `horizontal` on the top and bottom
    /// (Flutter's `Border.symmetric`).
    pub fn symmetric(vertical: BorderSide, horizontal: BorderSide) -> Border {
        Border {
            top: horizontal,
            right: vertical,
            bottom: horizontal,
            left: vertical,
        }
    }

    pub fn top(mut self, side: BorderSide) -> Self {
        self.top = side;
        self
    }

    pub fn right(mut self, side: BorderSide) -> Self {
        self.right = side;
        self
    }

    pub fn bottom(mut self, side: BorderSide) -> Self {
        self.bottom = side;
        self
    }

    pub fn left(mut self, side: BorderSide) -> Self {
        self.left = side;
        self
    }

    /// Whether all four sides are the same.
    pub fn is_uniform(&self) -> bool {
        self.top == self.right && self.top == self.bottom && self.top == self.left
    }

    /// The widths, as the insets they give the child.
    pub fn dimensions(&self) -> EdgeInsets {
        EdgeInsets::only(
            self.left.width,
            self.top.width,
            self.right.width,
            self.bottom.width,
        )
    }
}

impl fmt::Display for Border {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = |s: &BorderSide| format!("{} {}", s.width, s.color);
        if self.is_uniform() {
            write!(f, "{}", side(&self.top))
        } else {
            write!(
                f,
                "{},{},{},{}",
                side(&self.top),
                side(&self.right),
                side(&self.bottom),
                side(&self.left)
            )
        }
    }
}

/// A shadow cast by a box. Shadows don't affect layout.
///
/// `BoxShadow::new().color(c).offset(Offset::new(0, 2)).blur_radius(4)`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    pub color: Color,
    pub offset: Offset,
    /// How blurry the edge is, in logical pixels (0: sharp).
    pub blur_radius: f32,
    /// How much the shadow is larger than the box (negative: smaller).
    pub spread_radius: f32,
}

impl Default for BoxShadow {
    fn default() -> Self {
        BoxShadow {
            color: Colors::BLACK,
            offset: Offset::ZERO,
            blur_radius: 0.0,
            spread_radius: 0.0,
        }
    }
}

impl BoxShadow {
    pub fn new() -> BoxShadow {
        BoxShadow::default()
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

    pub fn spread_radius(mut self, radius: impl IntoDp) -> Self {
        self.spread_radius = radius.into_dp();
        self
    }
}

impl fmt::Display for BoxShadow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {},{} blur {} spread {}",
            self.color, self.offset.dx, self.offset.dy, self.blur_radius, self.spread_radius
        )
    }
}

/// What a gradient does with the room beyond its ramp of colors, set by
/// `tile_mode` on [`LinearGradient`], [`RadialGradient`] and
/// [`SweepGradient`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileMode {
    /// The first and last colors extend, as CSS and Flutter do by default.
    #[default]
    Clamp,
    /// The ramp starts over, as CSS `repeating-linear-gradient` does.
    Repeat,
    /// The ramp runs back and forth, so the colors meet where it turns.
    Mirror,
}

/// Colors blending along a line from `begin` to `end` (alignments within the
/// box: `(-1, -1)` is the top left). Beyond the ends the end colors extend.
///
/// `LinearGradient::new([Colors::BLUE, Colors::PURPLE])`
#[derive(Clone, Debug, PartialEq)]
pub struct LinearGradient {
    pub begin: Alignment,
    pub end: Alignment,
    pub colors: Vec<Color>,
    /// Where each color is, 0.0-1.0 along the line; `None`: evenly spaced.
    pub stops: Option<Vec<f32>>,
}

impl LinearGradient {
    /// Left to right (Flutter's default) through `colors`.
    pub fn new(colors: impl IntoIterator<Item = Color>) -> LinearGradient {
        LinearGradient {
            begin: Alignment::CENTER_LEFT,
            end: Alignment::CENTER_RIGHT,
            colors: colors.into_iter().collect(),
            stops: None,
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

    /// Points the gradient like CSS `linear-gradient(<degrees>deg, ..)`:
    /// 0 runs bottom to top, 90 left to right, 180 top to bottom, 270
    /// right to left. The line is long enough that the corners get exactly
    /// the first and last colors, which holds for a square box; in other
    /// shapes the line is skewed by the aspect ratio, as with
    /// [`begin`](Self::begin) / [`end`](Self::end). Replaces both.
    pub fn angle(mut self, degrees: f32) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        let reach = s.abs() + c.abs();
        let (x, y) = (s * reach, -c * reach);
        self.begin = Alignment::new(-x, -y);
        self.end = Alignment::new(x, y);
        self
    }

    /// One stop per color, increasing.
    pub fn stops(mut self, stops: impl IntoIterator<Item = f32>) -> Self {
        self.stops = Some(stops.into_iter().collect());
        self
    }

    /// Repeats the colors `times` times across the box, instead of letting
    /// the first and last extend: [`TileMode::Repeat`] starts the ramp
    /// over each time, as CSS `repeating-linear-gradient` does, and
    /// [`TileMode::Mirror`] runs it back and forth.
    /// [`TileMode::Clamp`], the default, changes nothing, and so does
    /// `times` below 2.
    ///
    /// It rewrites the colors and stops, squeezing the ramp into each
    /// `1 / times` of the box, so set `stops` (within 0.0-1.0) before it.
    pub fn tile_mode(mut self, mode: TileMode, times: u32) -> Self {
        if let Some((colors, stops)) =
            tiled_stops(&self.colors, &self.resolved_stops(), mode, times)
        {
            self.colors = colors;
            self.stops = Some(stops);
        }
        self
    }

    /// Blends the colors in OKLab, as CSS `linear-gradient(in oklab, ..)`:
    /// even steps to the eye, without the grey middle of blue to yellow in
    /// sRGB. It adds stops between the colors, so set `stops` before it.
    pub fn oklab(mut self) -> Self {
        let (colors, stops) = oklab_stops(&self.colors, &self.resolved_stops());
        self.colors = colors;
        self.stops = Some(stops);
        self
    }

    /// The stops, evenly spaced if unset, one per color.
    pub fn resolved_stops(&self) -> Vec<f32> {
        resolve_stops(&self.colors, &self.stops)
    }
}

/// `stops` if there is one per color, else evenly spaced.
fn resolve_stops(colors: &[Color], stops: &Option<Vec<f32>>) -> Vec<f32> {
    match stops {
        Some(s) if s.len() == colors.len() => s.clone(),
        _ => {
            let n = colors.len();
            (0..n)
                .map(|i| {
                    if n < 2 {
                        0.0
                    } else {
                        i as f32 / (n - 1) as f32
                    }
                })
                .collect()
        }
    }
}

fn fmt_colors(
    f: &mut fmt::Formatter<'_>,
    colors: &[Color],
    stops: &Option<Vec<f32>>,
) -> fmt::Result {
    let colors: Vec<String> = colors.iter().map(|c| c.to_string()).collect();
    write!(f, "[{}]", colors.join(" "))?;
    if let Some(stops) = stops {
        write!(f, " stops {stops:?}")?;
    }
    Ok(())
}

/// Colors spreading out from `center` in circles; beyond `radius` the
/// last color extends.
///
/// `RadialGradient::new([Colors::WHITE, Colors::BLUE]).radius(0.8)`
#[derive(Clone, Debug, PartialEq)]
pub struct RadialGradient {
    /// In the box (`Alignment::CENTER`, the default, is its middle).
    pub center: Alignment,
    /// As a fraction of the box's shorter side (default 0.5).
    pub radius: f32,
    pub colors: Vec<Color>,
    /// Where each color is, 0.0 (centre) to 1.0 (radius); `None`: evenly.
    pub stops: Option<Vec<f32>>,
}

impl RadialGradient {
    pub fn new(colors: impl IntoIterator<Item = Color>) -> RadialGradient {
        RadialGradient {
            center: Alignment::CENTER,
            radius: 0.5,
            colors: colors.into_iter().collect(),
            stops: None,
        }
    }

    pub fn center(mut self, center: Alignment) -> Self {
        self.center = center;
        self
    }

    /// As a fraction of the box's shorter side.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// One stop per color, increasing.
    pub fn stops(mut self, stops: impl IntoIterator<Item = f32>) -> Self {
        self.stops = Some(stops.into_iter().collect());
        self
    }

    /// Repeats the colors `times` times across the box, instead of letting
    /// the first and last extend: [`TileMode::Repeat`] starts the ramp
    /// over each time, as CSS `repeating-radial-gradient` does, and
    /// [`TileMode::Mirror`] runs it back and forth.
    /// [`TileMode::Clamp`], the default, changes nothing, and so does
    /// `times` below 2.
    ///
    /// It rewrites the colors and stops, squeezing the ramp into each
    /// `1 / times` of the box, so set `stops` (within 0.0-1.0) before it.
    pub fn tile_mode(mut self, mode: TileMode, times: u32) -> Self {
        if let Some((colors, stops)) =
            tiled_stops(&self.colors, &self.resolved_stops(), mode, times)
        {
            self.colors = colors;
            self.stops = Some(stops);
        }
        self
    }

    /// Blends the colors in OKLab, as CSS `radial-gradient(in oklab, ..)`:
    /// even steps to the eye, without the grey middle of blue to yellow in
    /// sRGB. It adds stops between the colors, so set `stops` before it.
    pub fn oklab(mut self) -> Self {
        let (colors, stops) = oklab_stops(&self.colors, &self.resolved_stops());
        self.colors = colors;
        self.stops = Some(stops);
        self
    }

    pub fn resolved_stops(&self) -> Vec<f32> {
        resolve_stops(&self.colors, &self.stops)
    }
}

impl fmt::Display for RadialGradient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "radial {},{} r{} ",
            self.center.x, self.center.y, self.radius
        )?;
        fmt_colors(f, &self.colors, &self.stops)
    }
}

/// Colors around `center`, clockwise from `start_angle` to `end_angle`
/// (in degrees; 0 points right, as in Flutter, which uses radians).
///
/// `SweepGradient::new([Colors::RED, Colors::YELLOW, Colors::RED])`
#[derive(Clone, Debug, PartialEq)]
pub struct SweepGradient {
    pub center: Alignment,
    pub start_angle: f32,
    /// Default 360: all the way round.
    pub end_angle: f32,
    pub colors: Vec<Color>,
    pub stops: Option<Vec<f32>>,
}

impl SweepGradient {
    pub fn new(colors: impl IntoIterator<Item = Color>) -> SweepGradient {
        SweepGradient {
            center: Alignment::CENTER,
            start_angle: 0.0,
            end_angle: 360.0,
            colors: colors.into_iter().collect(),
            stops: None,
        }
    }

    pub fn center(mut self, center: Alignment) -> Self {
        self.center = center;
        self
    }

    /// In degrees, clockwise from pointing right.
    pub fn start_angle(mut self, degrees: f32) -> Self {
        self.start_angle = degrees;
        self
    }

    /// In degrees, clockwise from pointing right.
    pub fn end_angle(mut self, degrees: f32) -> Self {
        self.end_angle = degrees;
        self
    }

    /// One stop per color, increasing.
    pub fn stops(mut self, stops: impl IntoIterator<Item = f32>) -> Self {
        self.stops = Some(stops.into_iter().collect());
        self
    }

    /// Repeats the colors `times` times across the box, instead of letting
    /// the first and last extend: [`TileMode::Repeat`] starts the ramp
    /// over each time, as CSS `repeating-conic-gradient` does, and
    /// [`TileMode::Mirror`] runs it back and forth.
    /// [`TileMode::Clamp`], the default, changes nothing, and so does
    /// `times` below 2.
    ///
    /// It rewrites the colors and stops, squeezing the ramp into each
    /// `1 / times` of the box, so set `stops` (within 0.0-1.0) before it.
    pub fn tile_mode(mut self, mode: TileMode, times: u32) -> Self {
        if let Some((colors, stops)) =
            tiled_stops(&self.colors, &self.resolved_stops(), mode, times)
        {
            self.colors = colors;
            self.stops = Some(stops);
        }
        self
    }

    /// Blends the colors in OKLab, as CSS `conic-gradient(in oklab, ..)`:
    /// even steps to the eye, without the grey middle of blue to yellow in
    /// sRGB. It adds stops between the colors, so set `stops` before it.
    pub fn oklab(mut self) -> Self {
        let (colors, stops) = oklab_stops(&self.colors, &self.resolved_stops());
        self.colors = colors;
        self.stops = Some(stops);
        self
    }

    pub fn resolved_stops(&self) -> Vec<f32> {
        resolve_stops(&self.colors, &self.stops)
    }
}

impl fmt::Display for SweepGradient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "sweep {},{} {}..{} ",
            self.center.x, self.center.y, self.start_angle, self.end_angle
        )?;
        fmt_colors(f, &self.colors, &self.stops)
    }
}

/// A [`BoxDecoration`]'s gradient fill: linear, radial or sweep. Each of
/// them converts into one, so `.gradient(..)` takes any.
#[derive(Clone, Debug, PartialEq)]
pub enum Gradient {
    Linear(LinearGradient),
    Radial(RadialGradient),
    Sweep(SweepGradient),
}

impl Gradient {
    pub fn colors(&self) -> &[Color] {
        match self {
            Gradient::Linear(g) => &g.colors,
            Gradient::Radial(g) => &g.colors,
            Gradient::Sweep(g) => &g.colors,
        }
    }

    pub fn stops(&self) -> &Option<Vec<f32>> {
        match self {
            Gradient::Linear(g) => &g.stops,
            Gradient::Radial(g) => &g.stops,
            Gradient::Sweep(g) => &g.stops,
        }
    }

    /// The stops, evenly spaced if unset, one per color.
    pub fn resolved_stops(&self) -> Vec<f32> {
        resolve_stops(self.colors(), self.stops())
    }
}

/// A color in OKLab (<https://bottosson.github.io/posts/oklab/>):
/// lightness, green-red, blue-yellow, each times alpha, and alpha. Blending
/// them premultiplied, as CSS does, keeps a transparent end from tinting.
type Oklab = [f32; 4];

fn to_oklab(c: Color) -> Oklab {
    let linear = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(c.red()), linear(c.green()), linear(c.blue()));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let alpha = c.alpha() as f32 / 255.0;
    [
        alpha * (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s),
        alpha * (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s),
        alpha * (0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s),
        alpha,
    ]
}

fn from_oklab([l, a, b, alpha]: Oklab) -> Color {
    if alpha <= 0.0 {
        return Color::new(0);
    }
    let (l, a, b) = (l / alpha, a / alpha, b / alpha);
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let channel = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    };
    Color::from_argb(
        (alpha * 255.0).round() as u8,
        channel(4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z),
        channel(-1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z),
        channel(-0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z),
    )
}

/// `colors` at `stops` laid out `times` times across 0.0-1.0, every other
/// copy reversed when `mode` mirrors. `None` when there is nothing to do:
/// the platforms clamp, which is already [`TileMode::Clamp`].
fn tiled_stops(
    colors: &[Color],
    stops: &[f32],
    mode: TileMode,
    times: u32,
) -> Option<(Vec<Color>, Vec<f32>)> {
    let mirror = match mode {
        TileMode::Clamp => return None,
        TileMode::Repeat => false,
        TileMode::Mirror => true,
    };
    if times < 2 || colors.len() < 2 {
        return None;
    }
    let span = 1.0 / times as f32;
    let last = colors.len() - 1;
    let mut out: (Vec<Color>, Vec<f32>) = (Vec::new(), Vec::new());
    for tile in 0..times {
        let base = tile as f32 * span;
        let flip = mirror && tile % 2 == 1;
        for i in 0..colors.len() {
            let (color, stop) = if flip {
                (colors[last - i], 1.0 - stops[last - i])
            } else {
                (colors[i], stops[i])
            };
            let at = base + stop * span;
            // Where a mirrored ramp turns, it repeats the color it turns on.
            if out.1.last().is_some_and(|&prev| prev >= at) && out.0.last() == Some(&color) {
                continue;
            }
            out.0.push(color);
            out.1.push(at);
        }
    }
    Some(out)
}

/// `colors` at `stops` with stops added between them, so that the sRGB
/// blend the platforms draw follows the OKLab one.
fn oklab_stops(colors: &[Color], stops: &[f32]) -> (Vec<Color>, Vec<f32>) {
    let mut out = (Vec::new(), Vec::new());
    for (i, (&color, &stop)) in colors.iter().zip(stops).enumerate() {
        if i > 0 && colors[i - 1] != color && stops[i - 1] < stop {
            let ends = (to_oklab(colors[i - 1]), to_oklab(color));
            split_oklab(
                ends,
                (stops[i - 1], stop),
                (0.0, colors[i - 1]),
                (1.0, color),
                0,
                &mut out,
            );
        }
        out.0.push(color);
        out.1.push(stop);
    }
    out
}

/// Adds the stops needed strictly between `from` and `to` (a position
/// between `ends`, 0.0-1.0, and the color there), halving until sRGB
/// blending is within 2/255 of OKLab. Even steps would not do: near black
/// the two part quickly, elsewhere a few stops are enough.
fn split_oklab(
    ends: (Oklab, Oklab),
    stops: (f32, f32),
    from: (f32, Color),
    to: (f32, Color),
    depth: u32,
    out: &mut (Vec<Color>, Vec<f32>),
) {
    let blend = |at| from_oklab(std::array::from_fn(|i| lerp_f32(ends.0[i], ends.1[i], at)));
    let close = |t| {
        let want = blend(lerp_f32(from.0, to.0, t));
        let drawn = lerp_color(from.1, to.1, t);
        // What is nearly transparent hardly shows its color.
        let seen = want.alpha() as f32 / 255.0;
        let off = |a: u8, b: u8| a.abs_diff(b) as f32;
        off(want.alpha(), drawn.alpha()) <= 2.0
            && off(want.red(), drawn.red()) * seen <= 2.0
            && off(want.green(), drawn.green()) * seen <= 2.0
            && off(want.blue(), drawn.blue()) * seen <= 2.0
    };
    // Not only in the middle, where the two blends can cross.
    if depth >= 7 || [0.25, 0.5, 0.75].into_iter().all(close) {
        return;
    }
    let at = (from.0 + to.0) / 2.0;
    let mid = blend(at);
    split_oklab(ends, stops, from, (at, mid), depth + 1, out);
    out.0.push(mid);
    out.1.push(lerp_f32(stops.0, stops.1, at));
    split_oklab(ends, stops, (at, mid), to, depth + 1, out);
}

/// `a` to `b` by `t` (0.0 is `a`, 1.0 is `b`), per channel, in sRGB.
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let ch = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::from_argb(
        ch(a.alpha(), b.alpha()),
        ch(a.red(), b.red()),
        ch(a.green(), b.green()),
        ch(a.blue(), b.blue()),
    )
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_alignment(a: Alignment, b: Alignment, t: f32) -> Alignment {
    Alignment::new(lerp_f32(a.x, b.x, t), lerp_f32(a.y, b.y, t))
}

/// The color at `pos` (0.0-1.0) along `colors` placed at `stops`; the end
/// colors extend beyond the ends.
fn color_at(colors: &[Color], stops: &[f32], pos: f32) -> Color {
    let (Some(&first), Some(&last)) = (colors.first(), colors.last()) else {
        return Color::new(0);
    };
    if pos <= stops[0] {
        return first;
    }
    for i in 1..colors.len() {
        if pos <= stops[i] {
            let span = stops[i] - stops[i - 1];
            let t = if span <= f32::EPSILON {
                1.0
            } else {
                (pos - stops[i - 1]) / span
            };
            return lerp_color(colors[i - 1], colors[i], t);
        }
    }
    last
}

/// Colors and stops of `a` and `b` blended by `t`. With equal counts and
/// stops they blend pairwise; otherwise both are sampled at the union of
/// their stops first.
fn lerp_stops(
    (ac, asts): (&[Color], Vec<f32>),
    (bc, bsts): (&[Color], Vec<f32>),
    t: f32,
) -> (Vec<Color>, Option<Vec<f32>>) {
    if ac.is_empty() || bc.is_empty() {
        return (if t < 0.5 { ac.to_vec() } else { bc.to_vec() }, None);
    }
    if ac.len() == bc.len() && asts == bsts {
        let colors = ac
            .iter()
            .zip(bc)
            .map(|(&x, &y)| lerp_color(x, y, t))
            .collect();
        let stops = asts
            .iter()
            .zip(&bsts)
            .map(|(&x, &y)| lerp_f32(x, y, t))
            .collect();
        return (colors, Some(stops));
    }
    let mut union: Vec<f32> = asts.iter().chain(&bsts).copied().collect();
    union.sort_by(|x, y| x.total_cmp(y));
    union.dedup();
    let colors = union
        .iter()
        .map(|&p| lerp_color(color_at(ac, &asts, p), color_at(bc, &bsts, p), t))
        .collect();
    (colors, Some(union))
}

impl Gradient {
    /// The gradient `t` of the way from `self` to `other` (0.0 is `self`,
    /// 1.0 is `other`), for animating between two. Colors blend per
    /// channel in sRGB; alignments, radius and angles blend linearly. If
    /// the colors or stops differ in number, both are sampled at all of
    /// their stops first. Gradients of different kinds can't blend, so
    /// the result snaps from `self` to `other` at `t = 0.5`.
    pub fn lerp(&self, other: &Gradient, t: f32) -> Gradient {
        let blend = || {
            lerp_stops(
                (self.colors(), self.resolved_stops()),
                (other.colors(), other.resolved_stops()),
                t,
            )
        };
        match (self, other) {
            (Gradient::Linear(a), Gradient::Linear(b)) => {
                let (colors, stops) = blend();
                Gradient::Linear(LinearGradient {
                    begin: lerp_alignment(a.begin, b.begin, t),
                    end: lerp_alignment(a.end, b.end, t),
                    colors,
                    stops,
                })
            }
            (Gradient::Radial(a), Gradient::Radial(b)) => {
                let (colors, stops) = blend();
                Gradient::Radial(RadialGradient {
                    center: lerp_alignment(a.center, b.center, t),
                    radius: lerp_f32(a.radius, b.radius, t),
                    colors,
                    stops,
                })
            }
            (Gradient::Sweep(a), Gradient::Sweep(b)) => {
                let (colors, stops) = blend();
                Gradient::Sweep(SweepGradient {
                    center: lerp_alignment(a.center, b.center, t),
                    start_angle: lerp_f32(a.start_angle, b.start_angle, t),
                    end_angle: lerp_f32(a.end_angle, b.end_angle, t),
                    colors,
                    stops,
                })
            }
            _ => {
                if t < 0.5 {
                    self.clone()
                } else {
                    other.clone()
                }
            }
        }
    }
}

impl From<LinearGradient> for Gradient {
    fn from(g: LinearGradient) -> Gradient {
        Gradient::Linear(g)
    }
}

impl From<RadialGradient> for Gradient {
    fn from(g: RadialGradient) -> Gradient {
        Gradient::Radial(g)
    }
}

impl From<SweepGradient> for Gradient {
    fn from(g: SweepGradient) -> Gradient {
        Gradient::Sweep(g)
    }
}

impl fmt::Display for Gradient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Gradient::Linear(g) => g.fmt(f),
            Gradient::Radial(g) => g.fmt(f),
            Gradient::Sweep(g) => g.fmt(f),
        }
    }
}

impl fmt::Display for LinearGradient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let colors: Vec<String> = self.colors.iter().map(|c| c.to_string()).collect();
        write!(
            f,
            "{},{} -> {},{} [{}]",
            self.begin.x,
            self.begin.y,
            self.end.x,
            self.end.y,
            colors.join(" ")
        )?;
        if let Some(stops) = &self.stops {
            write!(f, " stops {stops:?}")?;
        }
        Ok(())
    }
}

/// The shape a [`BoxDecoration`] fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoxShape {
    #[default]
    Rectangle,
    /// A circle centred in the box, as wide as its shorter side. Ignores
    /// `border_radius`.
    Circle,
}

/// How to paint a box: fill (color or gradient), border, rounded corners
/// and shadows. Children are not clipped (wrap them in `ClipRRect`).
///
/// ```text
/// BoxDecoration::new()
///     .color(Colors::WHITE)
///     .border_radius(BorderRadius::circular(12))
///     .box_shadow([BoxShadow::new().color(Color::new(0x33000000)).blur_radius(8)])
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoxDecoration {
    pub color: Option<Color>,
    /// Drawn instead of `color` when both are set.
    pub gradient: Option<Gradient>,
    pub border: Option<Border>,
    pub border_radius: Option<BorderRadius>,
    /// Painted in order, under the box.
    pub box_shadow: Vec<BoxShadow>,
    pub shape: BoxShape,
}

impl BoxDecoration {
    pub fn new() -> BoxDecoration {
        BoxDecoration::default()
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// A `LinearGradient`, `RadialGradient` or `SweepGradient`.
    pub fn gradient(mut self, gradient: impl Into<Gradient>) -> Self {
        self.gradient = Some(gradient.into());
        self
    }

    pub fn border(mut self, border: Border) -> Self {
        self.border = Some(border);
        self
    }

    pub fn border_radius(mut self, radius: BorderRadius) -> Self {
        self.border_radius = Some(radius);
        self
    }

    pub fn box_shadow(mut self, shadows: impl IntoIterator<Item = BoxShadow>) -> Self {
        self.box_shadow = shadows.into_iter().collect();
        self
    }

    pub fn shape(mut self, shape: BoxShape) -> Self {
        self.shape = shape;
        self
    }

    /// Whether it paints nothing.
    pub fn is_empty(&self) -> bool {
        self.color.is_none_or(|c| c.alpha() == 0)
            && self.gradient.is_none()
            && self
                .border
                .is_none_or(|b| b.dimensions() == EdgeInsets::ZERO)
            && self.box_shadow.is_empty()
    }

    /// Insets of the child: the border's widths.
    pub(crate) fn padding(&self) -> EdgeInsets {
        self.border.map_or(EdgeInsets::ZERO, |b| b.dimensions())
    }
}

impl fmt::Display for BoxDecoration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if let Some(c) = self.color {
            parts.push(format!("color {c}"));
        }
        if let Some(g) = &self.gradient {
            parts.push(format!("gradient {g}"));
        }
        if let Some(b) = &self.border {
            parts.push(format!("border {b}"));
        }
        if let Some(r) = &self.border_radius {
            parts.push(format!("radius {r}"));
        }
        for s in &self.box_shadow {
            parts.push(format!("shadow {s}"));
        }
        if self.shape == BoxShape::Circle {
            parts.push("circle".into());
        }
        if parts.is_empty() {
            parts.push("none".into());
        }
        f.write_str(&parts.join("; "))
    }
}

#[cfg(test)]
mod gradient_angle_tests {
    use super::*;

    fn ends(deg: f32) -> ((f32, f32), (f32, f32)) {
        let g = LinearGradient::new([Color::new(0), Color::new(1)]).angle(deg);
        let r = |v: f32| (v * 1000.0).round() / 1000.0 + 0.0;
        ((r(g.begin.x), r(g.begin.y)), (r(g.end.x), r(g.end.y)))
    }

    #[test]
    fn right_angles_match_css() {
        assert_eq!(ends(0.0), ((0.0, 1.0), (0.0, -1.0)));
        assert_eq!(ends(90.0), ((-1.0, 0.0), (1.0, 0.0)));
        assert_eq!(ends(180.0), ((0.0, -1.0), (0.0, 1.0)));
        assert_eq!(ends(270.0), ((1.0, 0.0), (-1.0, 0.0)));
    }

    #[test]
    fn diagonals_run_corner_to_corner() {
        assert_eq!(ends(135.0), ((-1.0, -1.0), (1.0, 1.0)));
        assert_eq!(ends(45.0), ((-1.0, 1.0), (1.0, -1.0)));
    }
}

#[cfg(test)]
mod gradient_lerp_tests {
    use super::*;

    const RED: Color = Color::from_argb(255, 255, 0, 0);
    const BLUE: Color = Color::from_argb(255, 0, 0, 255);
    const GREEN: Color = Color::from_argb(255, 0, 255, 0);

    fn linear(colors: &[Color]) -> Gradient {
        LinearGradient::new(colors.iter().copied()).into()
    }

    #[test]
    fn ends_are_the_inputs() {
        let a = linear(&[RED, BLUE]);
        let b = linear(&[GREEN, RED]);
        let (Gradient::Linear(at0), Gradient::Linear(at1)) = (a.lerp(&b, 0.0), a.lerp(&b, 1.0))
        else {
            panic!("kind changed");
        };
        assert_eq!(at0.colors, vec![RED, BLUE]);
        assert_eq!(at1.colors, vec![GREEN, RED]);
    }

    #[test]
    fn midpoint_blends_colors_and_alignments() {
        let a: Gradient = LinearGradient::new([RED, BLUE])
            .begin(Alignment::TOP_LEFT)
            .end(Alignment::BOTTOM_RIGHT)
            .stops([0.0, 0.5])
            .into();
        let b: Gradient = LinearGradient::new([BLUE, RED]).stops([0.0, 0.5]).into();
        let Gradient::Linear(m) = a.lerp(&b, 0.5) else {
            panic!()
        };
        assert_eq!(m.colors[0], Color::from_argb(255, 128, 0, 128));
        assert_eq!(m.stops, Some(vec![0.0, 0.5]));
        assert_eq!(m.begin, Alignment::new(-1.0, -0.5));
    }

    #[test]
    fn different_color_counts_sample_the_union_of_stops() {
        let a = linear(&[RED, BLUE]);
        let b = linear(&[RED, GREEN, BLUE]);
        let Gradient::Linear(m) = a.lerp(&b, 0.5) else {
            panic!()
        };
        assert_eq!(m.stops, Some(vec![0.0, 0.5, 1.0]));
        assert_eq!(m.colors.len(), 3);
        assert_eq!(m.colors[0], RED);
        assert_eq!(m.colors[2], BLUE);
    }

    #[test]
    fn kinds_snap_at_the_half() {
        let a = linear(&[RED, BLUE]);
        let b: Gradient = RadialGradient::new([RED, BLUE]).into();
        assert_eq!(a.lerp(&b, 0.49), a);
        assert_eq!(a.lerp(&b, 0.5), b);
    }

    #[test]
    fn radial_and_sweep_blend_their_own_fields() {
        let a: Gradient = RadialGradient::new([RED, BLUE]).radius(0.2).into();
        let b: Gradient = RadialGradient::new([RED, BLUE]).radius(0.6).into();
        let Gradient::Radial(m) = a.lerp(&b, 0.5) else {
            panic!()
        };
        assert!((m.radius - 0.4).abs() < 1e-6);
        let a: Gradient = SweepGradient::new([RED, BLUE]).start_angle(0.0).into();
        let b: Gradient = SweepGradient::new([RED, BLUE]).start_angle(90.0).into();
        let Gradient::Sweep(m) = a.lerp(&b, 0.5) else {
            panic!()
        };
        assert_eq!(m.start_angle, 45.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over every pair of a palette, at 257 points: what is drawn (the
    /// stops blended in sRGB) is close to OKLab, with few stops.
    #[test]
    fn oklab_stops_follow_the_oklab_blend() {
        let levels = [0u8, 128, 255];
        let palette: Vec<Color> = (0..27)
            .map(|i| Color::from_argb(255, levels[i / 9], levels[i / 3 % 3], levels[i % 3]))
            .collect();
        let (mut worst, mut most) = (0, 0);
        for &a in &palette {
            for &b in &palette {
                let (colors, stops) = oklab_stops(&[a, b], &[0.0, 1.0]);
                most = most.max(colors.len());
                let (from, to) = (to_oklab(a), to_oklab(b));
                for i in 0..=256 {
                    let t = i as f32 / 256.0;
                    let want = from_oklab(std::array::from_fn(|k| lerp_f32(from[k], to[k], t)));
                    let got = color_at(&colors, &stops, t);
                    for (g, w) in [
                        (got.red(), want.red()),
                        (got.green(), want.green()),
                        (got.blue(), want.blue()),
                    ] {
                        worst = worst.max(g.abs_diff(w));
                    }
                }
            }
        }
        assert!(worst <= 4 && most <= 40, "off by {worst}, {most} stops");
    }
}
