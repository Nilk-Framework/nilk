//! Widgets that take input or load content: `GestureDetector`, `TextField`
//! and `Image`.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use crate::backend::{EventKind, NodeKind, PropValue};
use crate::hooks::use_signal;
use crate::layout::{Alignment, Dimension, IntoDimension, LayoutKind, Size, StackFit};
use crate::layout_widgets::{Stack, child_setter, element_widget};
use crate::rn::TextStyleSource;
use crate::style::Color;
use crate::text::{TextLayout, TextStyle};
use crate::widget::{
    DragEvent, Event, IntoEventHandler, Measure, Properties, TapEvent, VElement, Widget, component,
    element, key_string,
};

// ---------------------------------------------------------------------------
// GestureDetector

/// Recognizes gestures on its child: taps, double taps, long presses and
/// drags (pans). A native view; nested detectors: the innermost one that
/// handles a gesture gets it.
///
/// `GestureDetector::new().on_tap(|_| ..).child(..)`
pub struct GestureDetector(VElement);

fn tap(e: &Event) -> Option<TapEvent> {
    match e {
        Event::Tap(t) => Some(*t),
        _ => None,
    }
}
fn double_tap(e: &Event) -> Option<TapEvent> {
    match e {
        Event::DoubleTap(t) => Some(*t),
        _ => None,
    }
}
fn long_press(e: &Event) -> Option<TapEvent> {
    match e {
        Event::LongPress(t) => Some(*t),
        _ => None,
    }
}
fn pan_start(e: &Event) -> Option<DragEvent> {
    match e {
        Event::PanStart(d) => Some(*d),
        _ => None,
    }
}
fn pan_update(e: &Event) -> Option<DragEvent> {
    match e {
        Event::PanUpdate(d) => Some(*d),
        _ => None,
    }
}
fn pan_end(e: &Event) -> Option<DragEvent> {
    match e {
        Event::PanEnd(d) => Some(*d),
        _ => None,
    }
}

impl GestureDetector {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        GestureDetector(element(
            "GestureDetector",
            Some(NodeKind::View),
            LayoutKind::Box,
        ))
    }

    pub fn on_tap<M>(mut self, handler: impl IntoEventHandler<TapEvent, M>) -> Self {
        self.0.on(EventKind::Tap, handler.into_event_handler(), tap);
        self
    }

    pub fn on_double_tap<M>(mut self, handler: impl IntoEventHandler<TapEvent, M>) -> Self {
        self.0.on(
            EventKind::DoubleTap,
            handler.into_event_handler(),
            double_tap,
        );
        self
    }

    pub fn on_long_press<M>(mut self, handler: impl IntoEventHandler<TapEvent, M>) -> Self {
        self.0.on(
            EventKind::LongPress,
            handler.into_event_handler(),
            long_press,
        );
        self
    }

    pub fn on_pan_start<M>(mut self, handler: impl IntoEventHandler<DragEvent, M>) -> Self {
        self.0
            .on(EventKind::PanStart, handler.into_event_handler(), pan_start);
        self
    }

    pub fn on_pan_update<M>(mut self, handler: impl IntoEventHandler<DragEvent, M>) -> Self {
        self.0.on(
            EventKind::PanUpdate,
            handler.into_event_handler(),
            pan_update,
        );
        self
    }

    pub fn on_pan_end<M>(mut self, handler: impl IntoEventHandler<DragEvent, M>) -> Self {
        self.0
            .on(EventKind::PanEnd, handler.into_event_handler(), pan_end);
        self
    }
}

element_widget!(GestureDetector);
child_setter!(GestureDetector);

// ---------------------------------------------------------------------------
// TextField

/// The kind of keyboard a `TextField` shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextInputType {
    #[default]
    Text,
    Multiline,
    Number,
    Phone,
    EmailAddress,
    Url,
    VisiblePassword,
}

/// The keyboard's action button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextInputAction {
    #[default]
    Done,
    Go,
    Next,
    Search,
    Send,
    Newline,
}

/// Decoration of a `TextField` (the subset of Flutter's that maps to native
/// fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputDecoration {
    /// Shown while the field is empty.
    pub hint_text: Option<String>,
    /// The hint's style. Only its `color` is used: the hint is drawn in the
    /// field's font.
    pub hint_style: Option<TextStyle>,
    /// No border, underline or padding: the field is just its text, to put
    /// in a box of your own. Flutter's `InputDecoration.collapsed`.
    pub collapsed: bool,
}

impl InputDecoration {
    pub fn new() -> InputDecoration {
        InputDecoration::default()
    }

    /// A decoration without a border, underline or padding, showing `hint`
    /// while the field is empty (Flutter's `InputDecoration.collapsed`):
    ///
    /// `TextField::new().decoration(InputDecoration::collapsed("Add a note"))`
    pub fn collapsed(hint: impl Into<String>) -> InputDecoration {
        InputDecoration {
            hint_text: Some(hint.into()),
            hint_style: None,
            collapsed: true,
        }
    }

    pub fn hint_text(mut self, hint: impl Into<String>) -> Self {
        self.hint_text = Some(hint.into());
        self
    }

    /// The hint's style: only its `color` is used.
    pub fn hint_style(mut self, style: TextStyle) -> Self {
        self.hint_style = Some(style);
        self
    }
}

/// A native text input. Controlled with `value` and `on_changed`: the
/// field shows `value`, and what the user types arrives in `on_changed`
/// (it is not sent back, so the cursor never jumps). Without `value`, the
/// field keeps its own text. As wide as it may be, like Flutter's.
///
/// `TextField::new().value(email()).on_changed(move |s| email.set(s))`
pub struct TextField(VElement);

impl TextField {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut e = element("TextField", Some(NodeKind::TextField), LayoutKind::Leaf);
        e.measure = Measure::Native;
        e.layout.fill = [true, false];
        TextField(e)
    }

    /// The text to show.
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.0.set_prop("value", PropValue::Str(value.into()));
        self
    }

    /// Called with the new text on every edit.
    pub fn on_changed<M>(mut self, handler: impl IntoEventHandler<String, M>) -> Self {
        self.0.on(
            EventKind::TextChanged,
            handler.into_event_handler(),
            |e| match e {
                Event::TextChanged(t) => Some(t.clone()),
                _ => None,
            },
        );
        self
    }

    /// Called with the text when the keyboard's action button is pressed.
    pub fn on_submitted<M>(mut self, handler: impl IntoEventHandler<String, M>) -> Self {
        self.0.on(
            EventKind::TextSubmitted,
            handler.into_event_handler(),
            |e| match e {
                Event::TextSubmitted(t) => Some(t.clone()),
                _ => None,
            },
        );
        self
    }

    pub fn decoration(mut self, decoration: InputDecoration) -> Self {
        self.0
            .set_or_remove("hint", decoration.hint_text.map(PropValue::Str));
        let hint_color = decoration.hint_style.and_then(|s| s.color);
        self.0.set_or_remove(
            "hint_color",
            hint_color.map(|c| PropValue::Int(i64::from(c.0))),
        );
        self.0.set_or_remove(
            "collapsed",
            decoration.collapsed.then_some(PropValue::Bool(true)),
        );
        self
    }

    /// The text's style: its `font_family`, `font_size`, `font_weight`,
    /// `font_style`, `color` and `letter_spacing`. Unset fields keep the
    /// platform's. Takes a [`TextStyle`], a React Native [`Style`](crate::Style),
    /// or an array, slice, `Vec`, `Option` or tuple of up to six styles (use an
    /// array or `Vec` for more), merged left to right.
    ///
    /// Calling `style` more than once merges into the existing style: earlier
    /// fields stay wherever the later style leaves them unset.
    ///
    /// `TextField::new().style(TextStyle::new().font_size(15).color(Colors::BLACK))`
    pub fn style(mut self, style: impl TextStyleSource) -> Self {
        let mut layout = TextLayout::new("");
        style.apply_to(&mut layout);
        let s = layout.style;
        let e = &mut self.0;
        if let Some(family) = s.font_family {
            e.set_prop("font_family", PropValue::Str(family));
        }
        if let Some(size) = s.font_size {
            e.set_prop("font_size", PropValue::Float(size.into()));
        }
        if let Some(weight) = s.font_weight {
            e.set_prop("font_weight", PropValue::Int(weight.0.into()));
        }
        if let Some(font_style) = s.font_style {
            e.set_prop(
                "italic",
                PropValue::Bool(font_style == crate::text::FontStyle::Italic),
            );
        }
        if let Some(color) = s.color {
            e.set_prop("color", PropValue::Int(i64::from(color.0)));
        }
        if let Some(spacing) = s.letter_spacing {
            e.set_prop("letter_spacing", PropValue::Float(spacing.into()));
        }
        self
    }

    /// Hides the text (passwords).
    pub fn obscure_text(mut self, obscure: bool) -> Self {
        self.0.set_prop("obscure", PropValue::Bool(obscure));
        self
    }

    pub fn keyboard_type(mut self, kind: TextInputType) -> Self {
        self.0.set_prop("keyboard", PropValue::Int(kind as i64));
        self
    }

    pub fn text_input_action(mut self, action: TextInputAction) -> Self {
        self.0.set_prop("action", PropValue::Int(action as i64));
        self
    }

    /// Lines shown before the field scrolls (default 1).
    pub fn max_lines(mut self, lines: u32) -> Self {
        self.0.set_prop("max_lines", PropValue::Int(lines.into()));
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.0.set_prop("enabled", PropValue::Bool(enabled));
        self
    }
}

element_widget!(TextField);

// ---------------------------------------------------------------------------
// Image

/// How an image fills its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BoxFit {
    /// Stretched to the box (distorting).
    Fill,
    /// As large as fits entirely.
    Contain,
    /// Covers the box, cropped.
    Cover,
    FitWidth,
    FitHeight,
    /// Natural size, centred (cropped if larger).
    None,
    /// `None`, or `Contain` if the image is larger than the box.
    #[default]
    ScaleDown,
}

/// React Native's `resizeMode` for an [`Image`]; each is a [`BoxFit`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResizeMode {
    /// `BoxFit::Cover` (React Native's default).
    #[default]
    Cover,
    /// `BoxFit::Contain`.
    Contain,
    /// `BoxFit::Fill`.
    Stretch,
    /// Centred, scaled down only if larger: `BoxFit::ScaleDown`.
    Center,
}

impl From<ResizeMode> for BoxFit {
    fn from(m: ResizeMode) -> BoxFit {
        match m {
            ResizeMode::Cover => BoxFit::Cover,
            ResizeMode::Contain => BoxFit::Contain,
            ResizeMode::Stretch => BoxFit::Fill,
            ResizeMode::Center => BoxFit::ScaleDown,
        }
    }
}

/// An image from the app's assets or the network. Loaded natively, off the
/// UI thread, through a memory and a disk cache. Until loaded it has no
/// natural size (and shows `placeholder`); without `width`/`height` it then
/// takes its natural size (one logical pixel per image pixel, as Flutter),
/// scaled down to fit.
///
/// `Image::network(url).fit(BoxFit::Cover).width(80).height(80)`
pub struct Image {
    props: ImageProps,
    key: Option<String>,
}

type ErrorBuilder = Rc<dyn Fn(&str) -> Widget>;

#[doc(hidden)]
#[derive(Clone)]
pub struct ImageProps {
    src: String,
    width: Option<Dimension>,
    height: Option<Dimension>,
    fit: BoxFit,
    color: Option<Color>,
    placeholder: Option<Widget>,
    error_builder: Option<ErrorBuilder>,
}

impl Properties for ImageProps {
    fn memo_eq(&self, o: &Self) -> bool {
        self.placeholder.is_none()
            && o.placeholder.is_none()
            && self.error_builder.is_none()
            && o.error_builder.is_none()
            && (&self.src, self.width, self.height, self.fit, self.color)
                == (&o.src, o.width, o.height, o.fit, o.color)
    }
}

impl Image {
    fn with_src(src: String) -> Self {
        Image {
            props: ImageProps {
                src,
                width: None,
                height: None,
                fit: BoxFit::default(),
                color: None,
                placeholder: None,
                error_builder: None,
            },
            key: None,
        }
    }

    /// An image bundled with the app: `path` within the app's assets (the
    /// example's `assets/` folder).
    pub fn asset(path: impl Into<String>) -> Self {
        Image::with_src(format!("asset:{}", path.into()))
    }

    /// An image downloaded from an `http(s)` URL.
    pub fn network(url: impl Into<String>) -> Self {
        Image::with_src(url.into())
    }

    pub fn width(mut self, width: impl IntoDimension) -> Self {
        self.props.width = Some(width.into_dimension());
        self
    }

    pub fn height(mut self, height: impl IntoDimension) -> Self {
        self.props.height = Some(height.into_dimension());
        self
    }

    pub fn fit(mut self, fit: BoxFit) -> Self {
        self.props.fit = fit;
        self
    }

    /// React Native's name for [`fit`](Self::fit).
    pub fn resize_mode(self, mode: ResizeMode) -> Self {
        self.fit(mode.into())
    }

    /// Paints the image's opaque pixels this color, keeping their alpha
    /// (Flutter's `color` with `BlendMode.srcIn`): for icons.
    pub fn color(mut self, color: Color) -> Self {
        self.props.color = Some(color);
        self
    }

    /// React Native's name for [`color`](Self::color).
    pub fn tint_color(self, color: Color) -> Self {
        self.color(color)
    }

    /// Shown (over the image's box) while it loads.
    pub fn placeholder(mut self, placeholder: impl Into<Widget>) -> Self {
        self.props.placeholder = Some(placeholder.into());
        self
    }

    /// Builds what to show if loading fails, from the error message.
    pub fn error_builder<W: Into<Widget>>(mut self, f: impl Fn(&str) -> W + 'static) -> Self {
        self.props.error_builder = Some(Rc::new(move |e: &str| f(e).into()));
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

#[derive(Clone, PartialEq)]
enum ImageStatus {
    Loading,
    Loaded(Size),
    Failed(String),
}

fn render_image(p: ImageProps) -> Widget {
    // Keyed by source: a new `src` starts over as loading.
    let status = use_signal(|| (String::new(), ImageStatus::Loading));
    let current = status.with(|(src, s)| {
        if *src == p.src {
            s.clone()
        } else {
            ImageStatus::Loading
        }
    });
    let mut e = element("Image", Some(NodeKind::Image), LayoutKind::Leaf);
    e.layout.width = p.width;
    e.layout.height = p.height;
    e.measure = Measure::Intrinsic(match current {
        ImageStatus::Loaded(size) => size,
        _ => Size::ZERO,
    });
    e.set_prop("src", PropValue::Str(p.src.clone()));
    e.set_prop("fit", PropValue::Int(p.fit as i64));
    if let Some(c) = p.color {
        e.set_prop("tint", PropValue::Int(i64::from(c.0)));
    }
    let src = p.src.clone();
    e.listeners.push((
        EventKind::ImageLoad,
        Rc::new(RefCell::new(move |event: &Event| match event {
            Event::ImageLoaded(size) => status.set((src.clone(), ImageStatus::Loaded(*size))),
            Event::ImageFailed(err) => {
                log::warn!("image {src} failed: {err}");
                status.set((src.clone(), ImageStatus::Failed(err.clone())));
            }
            _ => {}
        })),
    ));
    let native = Widget::Element(Box::new(e));
    if p.placeholder.is_none() && p.error_builder.is_none() {
        return native;
    }
    // Same shape in every state, so the native image stays mounted. The
    // stack passes its constraints through, so the image sizes as it would
    // alone (a tight width from a stretching column, say).
    let overlay = match current {
        ImageStatus::Loading => p.placeholder.unwrap_or_default(),
        ImageStatus::Failed(err) => p.error_builder.map(|f| f(&err)).unwrap_or_default(),
        ImageStatus::Loaded(_) => Widget::Empty,
    };
    Stack::new()
        .alignment(Alignment::CENTER)
        .fit(StackFit::Passthrough)
        .children([native, overlay])
        .into()
}

impl From<Image> for Widget {
    fn from(i: Image) -> Widget {
        component(render_image, i.props).set_key(i.key)
    }
}
