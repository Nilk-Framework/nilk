//! Evaluating value expressions ([`nilk_hot::Expr`]): the constants,
//! constructors and builder methods of Nilk's style types that hot reload
//! knows. Anything else is "unknown": its edit needs a rebuild.
//!
//! Every entry is checked against the compiled code by the identity test
//! mode (each value in the test suite is evaluated here and compared), and
//! by the tests below.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::OnceLock;

use nilk_hot::{Expr, Lit};

use super::FromLit;
use crate::*;

pub(crate) type Value = Box<dyn Any>;

#[derive(Debug)]
pub(crate) enum EvalError {
    /// Not in the registry (a user type, or a method hot reload doesn't
    /// know): fine in compiled code, needs a rebuild to change.
    Unknown(String),
    /// Known, but used wrongly (wrong argument count or type).
    Invalid(String),
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EvalError::Unknown(what) => write!(f, "{what} is not known to hot reload"),
            EvalError::Invalid(why) => f.write_str(why),
        }
    }
}

type CtorFn = fn(&[Lit]) -> Result<Value, EvalError>;
type MethodFn = fn(Value, &[Lit]) -> Result<Value, EvalError>;
type EqFn = fn(&dyn Any, &dyn Any) -> bool;

#[derive(Default)]
struct Registry {
    consts: HashMap<&'static str, fn() -> Value>,
    ctors: HashMap<&'static str, CtorFn>,
    methods: HashMap<(TypeId, &'static str), MethodFn>,
    /// Type names and equality, for the types values can have.
    types: HashMap<TypeId, (&'static str, EqFn)>,
}

/// An argument of a constructor or method.
pub trait HotArg: Sized + 'static {
    #[doc(hidden)]
    fn from_arg(lit: &Lit) -> Result<Self, EvalError>;
}

macro_rules! lit_args {
    ($($t:ty),*) => {$(
        impl HotArg for $t {
            fn from_arg(lit: &Lit) -> Result<Self, EvalError> {
                <$t as FromLit>::from_lit(lit).ok_or_else(|| {
                    EvalError::Invalid(format!(
                        "expected {}, got {}",
                        stringify!($t),
                        lit.kind_name()
                    ))
                })
            }
        }
    )*};
}
lit_args!(u8, u32, i32, usize, f32, f64, bool, String, &'static str);

/// The types values can have: arguments by evaluation, plus their names
/// and equality.
macro_rules! value_types {
    ($($t:ident),* $(,)?) => {
        $(
            impl HotArg for $t {
                fn from_arg(lit: &Lit) -> Result<Self, EvalError> {
                    eval(lit)?.downcast::<$t>().map(|b| *b).map_err(|_| {
                        EvalError::Invalid(format!("expected a {}", stringify!($t)))
                    })
                }
            }
        )*
        fn register_types(r: &mut Registry) {
            $(
                r.types.insert(TypeId::of::<$t>(), (stringify!($t), |a, b| {
                    a.downcast_ref::<$t>() == b.downcast_ref::<$t>()
                }));
            )*
        }
    };
}
value_types!(
    Color,
    FontWeight,
    FontStyle,
    TextDecoration,
    TextDecorationStyle,
    TextShadow,
    TextAlign,
    TextOverflow,
    TextWidthBasis,
    TextStyle,
    EdgeInsets,
    BorderRadius,
    Border,
    BorderSide,
    BoxShadow,
    LinearGradient,
    RadialGradient,
    SweepGradient,
    BoxDecoration,
    BoxShape,
    Alignment,
    Offset,
    MainAxisAlignment,
    CrossAxisAlignment,
    MainAxisSize,
    Axis,
    FlexFit,
    StackFit,
    WrapAlignment,
    WrapCrossAlignment,
    FlexDirection,
    Position,
    FlexWrap,
    Overflow,
    TextTransform,
    ViewTransform,
    BoxFit,
    ResizeMode,
    ShapePath,
    BlendMode,
    ColorFilter,
    TextInputType,
    TextInputAction,
    InputDecoration,
);

/// A [`Style`], or an array of them merged left to right.
impl HotArg for Style {
    fn from_arg(lit: &Lit) -> Result<Self, EvalError> {
        if let Lit::Expr(Expr::Array(items)) = lit {
            return items.iter().try_fold(Style::new(), |acc, item| {
                Ok(acc.merge(Style::from_arg(item)?))
            });
        }
        eval(lit)?
            .downcast::<Style>()
            .map(|b| *b)
            .map_err(|_| EvalError::Invalid("expected a Style".into()))
    }
}

/// A [`Dimension`], or a plain number literal (as logical pixels).
impl HotArg for Dimension {
    fn from_arg(lit: &Lit) -> Result<Self, EvalError> {
        if let Some(dp) = f32::from_lit(lit) {
            return Ok(Dimension::Dp(dp));
        }
        eval(lit)?
            .downcast::<Dimension>()
            .map(|b| *b)
            .map_err(|_| EvalError::Invalid("expected a Dimension or number".into()))
    }
}

/// Any of the three gradients.
impl HotArg for Gradient {
    fn from_arg(lit: &Lit) -> Result<Self, EvalError> {
        let value = eval(lit)?;
        let value = match value.downcast::<LinearGradient>() {
            Ok(g) => return Ok(Gradient::Linear(*g)),
            Err(v) => v,
        };
        let value = match value.downcast::<RadialGradient>() {
            Ok(g) => return Ok(Gradient::Radial(*g)),
            Err(v) => v,
        };
        match value.downcast::<SweepGradient>() {
            Ok(g) => Ok(Gradient::Sweep(*g)),
            Err(_) => Err(EvalError::Invalid("expected a gradient".into())),
        }
    }
}

impl<T: HotArg> HotArg for Vec<T> {
    fn from_arg(lit: &Lit) -> Result<Self, EvalError> {
        match lit {
            Lit::Expr(Expr::Array(items)) => items.iter().map(T::from_arg).collect(),
            _ => Err(EvalError::Invalid(format!(
                "expected an array, got {}",
                lit.kind_name()
            ))),
        }
    }
}

fn arity(args: &[Lit], n: usize, what: &str) -> Result<(), EvalError> {
    if args.len() == n {
        Ok(())
    } else {
        Err(EvalError::Invalid(format!(
            "`{what}` takes {n} argument(s), not {}",
            args.len()
        )))
    }
}

/// `Type: NAME, ..`: constants and unit enum variants.
macro_rules! consts {
    ($r:ident; $($ty:ident: $($name:ident),* ;)*) => {$($(
        $r.consts.insert(
            concat!(stringify!($ty), "::", stringify!($name)),
            || Box::new($ty::$name),
        );
    )*)*};
}

/// `"Type::ctor"(arg: Type, ..) => expression;`
macro_rules! ctors {
    ($r:ident; $($path:literal ($($a:ident: $t:ty),*) => $e:expr;)*) => {$(
        $r.ctors.insert($path, |args: &[Lit]| {
            let names: &[&str] = &[$(stringify!($a)),*];
            arity(args, names.len(), $path)?;
            #[allow(unused_mut, unused_variables)]
            let mut it = args.iter();
            $(let $a: $t = <$t as HotArg>::from_arg(it.next().unwrap())?;)*
            Ok(Box::new($e) as Value)
        });
    )*};
}

/// `Type { method(arg: Type, ..); .. }`: builder methods (`self -> Self`).
macro_rules! methods {
    ($r:ident; $($ty:ty { $($m:ident($($a:ident: $t:ty),*);)* })*) => {$($(
        $r.methods.insert((TypeId::of::<$ty>(), stringify!($m)), |recv: Value, args: &[Lit]| {
            let names: &[&str] = &[$(stringify!($a)),*];
            arity(args, names.len(), stringify!($m))?;
            let recv: $ty = *recv.downcast::<$ty>().expect("looked up by type");
            #[allow(unused_mut, unused_variables)]
            let mut it = args.iter();
            $(let $a: $t = <$t as HotArg>::from_arg(it.next().unwrap())?;)*
            Ok(Box::new(recv.$m($($a),*)) as Value)
        });
    )*)*};
}

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut r = Registry::default();
        register_types(&mut r);
        r.types.insert(
            TypeId::of::<Style>(),
            ("Style", |a, b| {
                a.downcast_ref::<Style>() == b.downcast_ref::<Style>()
            }),
        );
        r.types.insert(
            TypeId::of::<Dimension>(),
            ("Dimension", |a, b| {
                a.downcast_ref::<Dimension>() == b.downcast_ref::<Dimension>()
            }),
        );
        consts! { r;
            Colors: TRANSPARENT, BLACK, WHITE, RED, PINK, PURPLE, INDIGO, BLUE, CYAN, TEAL,
                GREEN, LIME, YELLOW, AMBER, ORANGE, BROWN, GREY;
            FontWeight: W100, W200, W300, W400, W500, W600, W700, W800, W900, NORMAL, BOLD;
            FontStyle: Normal, Italic;
            TextDecoration: None, Underline, LineThrough, UnderlineLineThrough;
            TextDecorationStyle: Solid, Double, Dotted, Dashed, Wavy;
            TextAlign: Left, Right, Center, Justify, Start, End;
            TextOverflow: Clip, Ellipsis, Visible;
            TextWidthBasis: Parent, LongestLine;
            EdgeInsets: ZERO;
            BorderRadius: ZERO;
            BorderSide: NONE;
            Offset: ZERO;
            ViewTransform: IDENTITY;
            Alignment: TOP_LEFT, TOP_CENTER, TOP_RIGHT, CENTER_LEFT, CENTER, CENTER_RIGHT,
                BOTTOM_LEFT, BOTTOM_CENTER, BOTTOM_RIGHT;
            MainAxisAlignment: Start, End, Center, SpaceBetween, SpaceAround, SpaceEvenly;
            JustifyContent: Start, End, Center, SpaceBetween, SpaceAround, SpaceEvenly;
            CrossAxisAlignment: Start, End, Center, Stretch, Baseline;
            AlignItems: Start, End, Center, Stretch, Baseline;
            MainAxisSize: Min, Max;
            Axis: Horizontal, Vertical;
            FlexFit: Tight, Loose;
            StackFit: Loose, Expand, Passthrough;
            WrapAlignment: Start, End, Center, SpaceBetween, SpaceAround, SpaceEvenly;
            WrapCrossAlignment: Start, End, Center;
            FlexDirection: Column, Row;
            Position: Relative, Absolute;
            FlexWrap: NoWrap, Wrap;
            Overflow: Visible, Hidden;
            TextTransform: None, Uppercase, Lowercase, Capitalize;
            AlignSelf: Start, End, Center, Stretch, Baseline;
            BoxShape: Rectangle, Circle;
            BoxFit: Fill, Contain, Cover, FitWidth, FitHeight, None, ScaleDown;
            ResizeMode: Cover, Contain, Stretch, Center;
            BlendMode: Clear, Src, Dst, SrcOver, DstOver, SrcIn, DstIn, SrcOut, DstOut, SrcATop,
                DstATop, Xor, Plus, Modulate, Screen, Overlay, Darken, Lighten, ColorDodge,
                ColorBurn, HardLight, SoftLight, Difference, Exclusion, Multiply, Hue,
                Saturation, Color, Luminosity;
            TextInputType: Text, Multiline, Number, Phone, EmailAddress, Url, VisiblePassword;
            TextInputAction: Done, Go, Next, Search, Send, Newline;
        }
        ctors! { r;
            "Color::new"(argb: u32) => Color::new(argb);
            "Color::from_argb"(a: u8, red: u8, g: u8, b: u8) => Color::from_argb(a, red, g, b);
            "Color::from_rgba"(red: u8, g: u8, b: u8, o: f32) => Color::from_rgba(red, g, b, o);
            "Color::hex"(s: String) => match Color::try_hex(&s) {
                Some(c) => c,
                None => return Err(EvalError::Invalid(format!("`{s}` is not a hex color"))),
            };
            "TextStyle::new"() => TextStyle::new();
            "TextShadow::new"() => TextShadow::new();
            "EdgeInsets::all"(v: f32) => EdgeInsets::all(v);
            "EdgeInsets::symmetric"(h: f32, v: f32) => EdgeInsets::symmetric(h, v);
            "EdgeInsets::only"(l: f32, t: f32, rt: f32, b: f32) => EdgeInsets::only(l, t, rt, b);
            "BorderRadius::circular"(v: f32) => BorderRadius::circular(v);
            "BorderRadius::only"(tl: f32, tr: f32, br: f32, bl: f32) =>
                BorderRadius::only(tl, tr, br, bl);
            "Border::new"() => Border::new();
            "Border::all"(c: Color, w: f32) => Border::all(c, w);
            "Border::from_side"(s: BorderSide) => Border::from_side(s);
            "Border::symmetric"(v: BorderSide, h: BorderSide) => Border::symmetric(v, h);
            "BorderSide::new"(c: Color, w: f32) => BorderSide::new(c, w);
            "BoxShadow::new"() => BoxShadow::new();
            "LinearGradient::new"(colors: Vec<Color>) => LinearGradient::new(colors);
            "RadialGradient::new"(colors: Vec<Color>) => RadialGradient::new(colors);
            "SweepGradient::new"(colors: Vec<Color>) => SweepGradient::new(colors);
            "BoxDecoration::new"() => BoxDecoration::new();
            "Alignment::new"(x: f32, y: f32) => Alignment::new(x, y);
            "Offset::new"(dx: f32, dy: f32) => Offset::new(dx, dy);
            "Style::new"() => Style::new();
            "Dimension::dp"(v: f32) => Dimension::dp(v);
            "Dimension::percent"(v: f32) => Dimension::percent(v);
            "ViewTransform::new"() => ViewTransform::new();
            "ShapePath::new"() => ShapePath::new();
            "ColorFilter::grayscale"() => ColorFilter::grayscale();
            "ColorFilter::mode"(c: Color, m: BlendMode) => ColorFilter::mode(c, m);
            "InputDecoration::new"() => InputDecoration::new();
            "InputDecoration::collapsed"(s: String) => InputDecoration::collapsed(s);
        }
        methods! { r;
            Color {
                with_opacity(o: f32);
            }
            TextStyle {
                color(c: Color);
                font_size(v: f32);
                font_weight(w: FontWeight);
                font_style(s: FontStyle);
                letter_spacing(v: f32);
                height(v: f32);
                decoration(d: TextDecoration);
                decoration_color(c: Color);
                decoration_style(s: TextDecorationStyle);
                word_spacing(v: f32);
                shadow(s: TextShadow);
                font_family(f: String);
                max_font_scale(m: f32);
            }
            Border {
                top(s: BorderSide);
                right(s: BorderSide);
                bottom(s: BorderSide);
                left(s: BorderSide);
            }
            BoxShadow {
                color(c: Color);
                offset(o: Offset);
                blur_radius(v: f32);
                spread_radius(v: f32);
            }
            LinearGradient {
                begin(a: Alignment);
                end(a: Alignment);
                stops(s: Vec<f32>);
            }
            RadialGradient {
                center(a: Alignment);
                radius(v: f32);
                stops(s: Vec<f32>);
            }
            SweepGradient {
                center(a: Alignment);
                start_angle(v: f32);
                end_angle(v: f32);
                stops(s: Vec<f32>);
            }
            BoxDecoration {
                color(c: Color);
                gradient(g: Gradient);
                border(b: Border);
                border_radius(b: BorderRadius);
                box_shadow(s: Vec<BoxShadow>);
                shape(s: BoxShape);
            }
            InputDecoration {
                hint_text(s: String);
                hint_style(s: TextStyle);
            }
            Style {
                flex_direction(v: FlexDirection);
                justify_content(v: JustifyContent);
                align_items(v: AlignItems);
                gap(v: f32);
                padding(v: f32);
                padding_horizontal(v: f32);
                padding_vertical(v: f32);
                padding_left(v: f32);
                padding_top(v: f32);
                padding_right(v: f32);
                padding_bottom(v: f32);
                margin(v: f32);
                margin_horizontal(v: f32);
                margin_vertical(v: f32);
                margin_left(v: f32);
                margin_top(v: f32);
                margin_right(v: f32);
                margin_bottom(v: f32);
                width(v: Dimension);
                height(v: Dimension);
                flex(v: f32);
                background_color(v: Color);
                border_radius(v: f32);
                border_width(v: f32);
                border_color(v: Color);
                opacity(v: f32);
                color(v: Color);
                font_size(v: f32);
                font_weight(v: FontWeight);
                text_align(v: TextAlign);
                position(v: Position);
                top(v: Dimension);
                left(v: Dimension);
                right(v: Dimension);
                bottom(v: Dimension);
                flex_wrap(v: FlexWrap);
                align_self(v: AlignSelf);
                flex_grow(v: f32);
                flex_shrink(v: f32);
                flex_basis(v: Dimension);
                min_width(v: Dimension);
                max_width(v: Dimension);
                min_height(v: Dimension);
                max_height(v: Dimension);
                aspect_ratio(v: f32);
                overflow(v: Overflow);
                border_top_left_radius(v: f32);
                border_top_right_radius(v: f32);
                border_bottom_right_radius(v: f32);
                border_bottom_left_radius(v: f32);
                border_top_width(v: f32);
                border_right_width(v: f32);
                border_bottom_width(v: f32);
                border_left_width(v: f32);
                border_top_color(v: Color);
                border_right_color(v: Color);
                border_bottom_color(v: Color);
                border_left_color(v: Color);
                shadow_color(v: Color);
                shadow_offset(v: Offset);
                shadow_opacity(v: f32);
                shadow_radius(v: f32);
                elevation(v: f32);
                transform(v: ViewTransform);
                z_index(v: i32);
                font_family(v: &'static str);
                font_style(v: FontStyle);
                letter_spacing(v: f32);
                line_height(v: f32);
                text_decoration_line(v: TextDecoration);
                text_decoration_color(v: Color);
                text_decoration_style(v: TextDecorationStyle);
                text_transform(v: TextTransform);
                text_shadow_color(v: Color);
                text_shadow_offset(v: Offset);
                text_shadow_radius(v: f32);
                max_font_size_multiplier(v: f32);
                merge(v: Style);
            }
            TextShadow {
                color(c: Color);
                offset(o: Offset);
                blur_radius(v: f32);
            }
            ShapePath {
                move_to(x: f32, y: f32);
                line_to(x: f32, y: f32);
                quad_to(cx: f32, cy: f32, x: f32, y: f32);
                cubic_to(ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32);
                close();
            }
            ViewTransform {
                translate(x: f32, y: f32);
                translate_x(v: f32);
                translate_y(v: f32);
                scale(v: f32);
                scale_x(v: f32);
                scale_y(v: f32);
                rotate(v: f32);
                rotate_x(v: f32);
                rotate_y(v: f32);
            }
        }
        r
    })
}

/// The registered name `path` is written as: itself, or a suffix of it of
/// two or more segments (`nilk::Colors::RED` is `Colors::RED`).
fn find<'r, V>(map: &'r HashMap<&'static str, V>, path: &str) -> Option<&'r V> {
    let segs: Vec<&str> = path.split("::").collect();
    (0..segs.len().saturating_sub(1)).find_map(|i| map.get(segs[i..].join("::").as_str()))
}

/// The value of a [`Lit::Expr`].
pub(crate) fn eval(lit: &Lit) -> Result<Value, EvalError> {
    let Lit::Expr(e) = lit else {
        return Err(EvalError::Invalid(format!(
            "{} is not a value",
            lit.kind_name()
        )));
    };
    let r = registry();
    match e {
        Expr::Path(p) => find(&r.consts, p)
            .map(|f| f())
            .ok_or_else(|| EvalError::Unknown(format!("`{p}`"))),
        Expr::Call { path, args } => match find(&r.ctors, path) {
            Some(f) => f(args),
            None => Err(EvalError::Unknown(format!("`{path}(..)`"))),
        },
        Expr::Method {
            receiver,
            name,
            args,
        } => {
            let recv = eval(receiver)?;
            let id = (*recv).type_id();
            match r.methods.get(&(id, name.as_str())) {
                Some(f) => f(recv, args),
                None => Err(EvalError::Unknown(format!(
                    "`{}.{name}(..)`",
                    type_name(id).unwrap_or("value")
                ))),
            }
        }
        // Arrays are only arguments (their element type comes from the
        // parameter).
        Expr::Array(_) => Err(EvalError::Unknown("an array".into())),
    }
}

pub(crate) fn type_name(id: TypeId) -> Option<&'static str> {
    registry().types.get(&id).map(|(n, _)| *n)
}

/// Whether two values of a registered type are equal (`None`: not a
/// registered type).
pub(crate) fn equal(a: &dyn Any, b: &dyn Any) -> Option<bool> {
    let (_, eq) = registry().types.get(&a.type_id())?;
    Some(eq(a, b))
}

/// [`HotArg`] for a builder's literal or value setter.
pub(crate) fn arg<T: HotArg>(name: &str, lit: &Lit) -> Result<T, String> {
    T::from_arg(lit).map_err(|e| format!("`{name}`: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(src: &str) -> Lit {
        // Built by hand here (nilk-syntax builds them in real use).
        fn parse(s: &str) -> Lit {
            let s = s.trim();
            if let Ok(i) = s.parse::<i64>() {
                return Lit::Int(i);
            }
            if let Ok(f) = s.parse::<f64>() {
                return Lit::Float(f);
            }
            if let Some((recv, rest)) = s.rsplit_once(").") {
                let (name, args) = rest.split_once('(').unwrap();
                return Lit::Expr(Expr::Method {
                    receiver: Box::new(parse(&format!("{recv})"))),
                    name: name.into(),
                    args: split(&args[..args.len() - 1]),
                });
            }
            if let Some((path, args)) = s.split_once('(') {
                return Lit::Expr(Expr::Call {
                    path: path.into(),
                    args: split(&args[..args.len() - 1]),
                });
            }
            Lit::Expr(Expr::Path(s.into()))
        }
        fn split(s: &str) -> Vec<Lit> {
            if s.trim().is_empty() {
                Vec::new()
            } else {
                s.split(',').map(parse).collect()
            }
        }
        parse(src)
    }

    fn get<T: 'static>(src: &str) -> T {
        *eval(&v(src))
            .unwrap_or_else(|e| panic!("{src}: {e}"))
            .downcast::<T>()
            .unwrap_or_else(|_| panic!("{src}: wrong type"))
    }

    #[test]
    fn evaluates_like_the_code() {
        assert_eq!(get::<Color>("Colors::RED"), Colors::RED);
        assert_eq!(get::<Color>("nilk::Colors::RED"), Colors::RED);
        assert_eq!(
            get::<CrossAxisAlignment>("AlignItems::Stretch"),
            AlignItems::Stretch
        );
        assert_eq!(
            get::<Color>("Color::new(4283385573)"),
            Color::new(0xFF4F_46E5)
        );
        assert_eq!(
            get::<TextStyle>("TextStyle::new().font_size(20).color(Colors::BLUE)"),
            TextStyle::new().font_size(20).color(Colors::BLUE)
        );
        assert_eq!(
            get::<EdgeInsets>("EdgeInsets::symmetric(8, 16.5)"),
            EdgeInsets::symmetric(8, 16.5)
        );
        assert_eq!(
            get::<Style>("Style::new().gap(4).font_weight(FontWeight::BOLD)"),
            Style::new().gap(4).font_weight(FontWeight::BOLD)
        );
        let merged = Lit::Expr(Expr::Method {
            receiver: Box::new(v("Style::new().gap(4).padding(8)")),
            name: "merge".into(),
            args: vec![v("Style::new().padding_top(2).opacity(0.5)")],
        });
        assert_eq!(
            *eval(&merged).unwrap().downcast::<Style>().unwrap(),
            Style::new()
                .gap(4)
                .padding(8)
                .merge(Style::new().padding_top(2).opacity(0.5))
        );
        let style_array = Lit::Expr(Expr::Array(vec![
            v("Style::new().gap(4).padding(8)"),
            v("Style::new().padding_top(2).opacity(0.5)"),
        ]));
        assert_eq!(
            Style::from_arg(&style_array).unwrap(),
            Style::new().gap(4).padding(8).padding_top(2).opacity(0.5)
        );
        assert_eq!(get::<Dimension>("Dimension::dp(16)"), Dimension::Dp(16.0));
        assert_eq!(
            get::<Dimension>("Dimension::percent(50)"),
            Dimension::Percent(50.0)
        );
        assert_eq!(
            Dimension::from_arg(&Lit::Int(12)).unwrap(),
            Dimension::Dp(12.0)
        );
        assert_eq!(
            Dimension::from_arg(&v("Dimension::percent(25)")).unwrap(),
            Dimension::Percent(25.0)
        );
        let hex = Lit::Expr(Expr::Call {
            path: "Color::hex".into(),
            args: vec![Lit::Str(vec![nilk_hot::Part::Text("#4F46E5".into())])],
        });
        assert_eq!(
            *eval(&hex).unwrap().downcast::<Color>().unwrap(),
            Color::hex("#4F46E5")
        );
        let gradient = Lit::Expr(Expr::Call {
            path: "LinearGradient::new".into(),
            args: vec![Lit::Expr(Expr::Array(vec![
                v("Colors::RED"),
                v("Colors::BLUE"),
            ]))],
        });
        assert_eq!(
            *eval(&gradient)
                .unwrap()
                .downcast::<LinearGradient>()
                .unwrap(),
            LinearGradient::new([Colors::RED, Colors::BLUE])
        );
    }

    /// Every constant evaluates to a value of a registered type, and every
    /// type `nilk-hot` treats as a value can be made here.
    #[test]
    fn registry_is_complete() {
        let r = registry();
        for path in r.consts.keys() {
            let value = eval(&v(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert!(
                type_name((*value).type_id()).is_some(),
                "{path}: unregistered type"
            );
        }
        for (id, name) in r.methods.keys() {
            assert!(
                r.types.contains_key(id),
                "`{name}` is on an unregistered type"
            );
        }
        for ty in nilk_hot::VALUE_TYPES {
            assert!(
                r.types.values().any(|(n, _)| n == ty),
                "{ty} is not a registered type"
            );
            let prefix = format!("{ty}::");
            assert!(
                r.ctors
                    .keys()
                    .chain(r.consts.keys())
                    .any(|k| k.starts_with(&prefix)),
                "{ty} can't be made"
            );
        }
    }

    #[test]
    fn unknown_and_invalid() {
        assert!(matches!(
            eval(&v("Palette::ACCENT")),
            Err(EvalError::Unknown(_))
        ));
        assert!(matches!(
            eval(&v("TextStyle::new().shout(2)")),
            Err(EvalError::Unknown(_))
        ));
        assert!(matches!(
            eval(&v("EdgeInsets::all(1, 2)")),
            Err(EvalError::Invalid(_))
        ));
        assert!(matches!(
            eval(&v("TextStyle::new().color(FontWeight::BOLD)")),
            Err(EvalError::Invalid(_))
        ));
        assert_eq!(
            equal(&Colors::RED, &Colors::RED),
            Some(true),
            "registered types compare"
        );
    }
}
