//! iOS backend for Nilk.
//!
//! # FFI surface
//! [`export_app!`] generates C functions in the app's `staticlib`
//! (declared in `runtime/nilk.h`):
//!
//! | Swift (`SceneDelegate`)                         | Rust          |
//! |-------------------------------------------------|---------------|
//! | `scene(_:willConnectTo:)` → `nilk_start(scene)` | [`start`]     |
//! | `sceneDidDisconnect(_:)` → `nilk_stop()`        | [`stop`]      |
//! | `sceneDidBecomeActive(_:)` and the other three activation callbacks → `nilk_app_state(n)` | [`app_state`] |
//! | `NilkPlugins.install()` → `nilk_plugins_init(f)`; plugins → `nilk_plugin_reply`, `nilk_plugin_emit` | [`plugins_init`], [`plugin_reply`], [`plugin_emit`] |
//! | a deep link (`connectionOptions.urlContexts`, `scene(_:openURLContexts:)`) → `nilk_open_url(url)` | [`open_url`] |
//!
//! Memory warnings reach the root view controller's
//! `didReceiveMemoryWarning`, in Rust.
//!
//! Taps don't pass through Swift: Rust defines an Objective-C class
//! (`NilkPressTarget`) and registers it with
//! `addTarget:action:forControlEvents:`. `Backend::request_flush` posts
//! [`flush`] to the main dispatch queue with GCD (`dispatch2`).
//!
//! # Layout
//! Containers are plain `UIView`s whose subviews get the frames Rust
//! computes (`setFrame:`, in points). The window's root view controller is
//! a Rust-defined `NilkViewController`: its `viewDidLayoutSubviews` reports
//! the view's size and safe area, and Rust lays out synchronously. Text is
//! measured with a sizing `UILabel` configured like the real ones.
//!
//! # Main thread
//! - UIKit calls the scene delegate and control actions on the main thread,
//!   and flushes are posted to the main queue.
//! - Every entry point obtains a [`MainThreadMarker`], which panics (caught
//!   and logged by `ffi_guard`) when called from any other thread.
//! - `objc2-ui-kit` requires that marker to create any view, so UIKit views
//!   cannot be created off the main thread.
//! - All state (including the `VirtualDom`) lives in a `thread_local!`.
//!
//! # Handles
//! Every UIKit object Rust creates is a `Retained<_>` (+1) in a table keyed
//! by [`NodeId`]; `destroy_node` releases it. `UIControl` does not retain
//! its targets, so the table owns each `NilkPressTarget` and detaches it from
//! its button before releasing it. [`stop`] unmounts the whole tree.
#![cfg(target_os = "ios")]

use std::cell::{Cell, RefCell};

mod date_picker;
mod navigation;
mod widgets;

use std::collections::HashMap;
use std::ffi::c_void;
use widgets::{EventTarget, ImageNode, bits};

use dispatch2::DispatchQueue;
use nilk_core::{
    Alignment, BorderRadius, BoxDecoration, BoxShape, ClipShape, Color, EdgeInsets, FontStyle,
    FontWeight, Gradient, PathVerb, Rect, Size, StyleProp, TextAlign, TextDecorationStyle,
    TextLayout, TextOverflow, TextStyle, ViewTransform, WindowMetrics,
};
use nilk_core::{
    Backend, Event, EventKind, NodeId, NodeKind, PressEvent, PropValue, Transition, VirtualDom,
    Widget,
};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class,
    msg_send, sel,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGMutablePath, CGPath};
use objc2_foundation::{
    NSArray, NSAttributedString, NSDictionary, NSMutableAttributedString, NSNotification,
    NSNotificationCenter, NSNumber, NSRange, NSString,
};
use objc2_quartz_core::{
    CACornerMask, CAGradientLayer, CALayer, CAShapeLayer, CATransform3D, kCAGradientLayerConic,
    kCAGradientLayerRadial,
};
use objc2_ui_kit::{
    NSFontAttributeName, NSForegroundColorAttributeName, NSKernAttributeName, NSLineBreakMode,
    NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSShadow, NSShadowAttributeName,
    NSStrikethroughColorAttributeName, NSStrikethroughStyleAttributeName, NSTextAlignment,
    NSUnderlineColorAttributeName, NSUnderlineStyle, NSUnderlineStyleAttributeName, UIButton,
    UIButtonType, UIColor, UIControlEvents, UIControlState, UIFont, UIFontDescriptorSymbolicTraits,
    UIFontWeightBlack, UIFontWeightBold, UIFontWeightHeavy, UIFontWeightLight, UIFontWeightMedium,
    UIFontWeightRegular, UIFontWeightSemibold, UIFontWeightThin, UIFontWeightUltraLight, UILabel,
    UIView, UIViewAutoresizing, UIViewController, UIWindow, UIWindowScene,
};
use objc2_ui_kit::{UIDatePicker, UIDatePickerStyle};
use objc2_ui_kit::{
    UIFontMetrics, UIGestureRecognizer, UIImageView, UIKeyboardFrameEndUserInfoKey, UIKeyboardType,
    UIKeyboardWillChangeFrameNotification, UILongPressGestureRecognizer, UIPanGestureRecognizer,
    UIReturnKeyType, UIScrollView, UIScrollViewContentInsetAdjustmentBehavior,
    UITapGestureRecognizer, UITextAutocapitalizationType, UITextBorderStyle, UITextField,
    UITextInputTraits, UITraitCollection, UITraitEnvironment, UIUserInterfaceStyle,
};

/// Generates the C entry points for an app whose root component is `$app`
/// (a `#[component]` without required props; mounted as `$app::new()`).
/// Use it once, in the `staticlib`.
#[macro_export]
macro_rules! export_app {
    ($app:ty) => {
        /// Called from `SceneDelegate.scene(_:willConnectTo:options:)` with
        /// an unretained pointer to the `UIWindowScene`.
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub extern "C" fn nilk_start(scene: *mut ::core::ffi::c_void) {
            $crate::start(scene, <$app>::new());
        }

        /// Called from `SceneDelegate.sceneDidDisconnect(_:)`.
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub extern "C" fn nilk_stop() {
            $crate::stop();
        }

        /// Called from the `SceneDelegate` activation callbacks: 0 active,
        /// 1 inactive, 2 background.
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub extern "C" fn nilk_app_state(state: i32) {
            $crate::app_state(state);
        }

        /// Called from the `SceneDelegate` with a deep link that opened
        /// the app (before `nilk_start` for the one that started it).
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nilk_open_url(url: *const ::core::ffi::c_char) {
            // SAFETY: Swift passes a NUL-terminated string, valid for the
            // call.
            unsafe { $crate::open_url(url) }
        }

        /// Called by `NilkPlugins.install()` (Swift).
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub extern "C" fn nilk_plugins_init(invoke: $crate::PluginInvoke) {
            $crate::plugins_init(invoke);
        }

        /// Called by Swift plugins (any thread) to answer a call.
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nilk_plugin_reply(
            id: u64,
            ok: bool,
            payload: *const u8,
            len: usize,
        ) {
            // SAFETY: Swift passes `len` readable bytes at `payload`, valid
            // for the call.
            unsafe { $crate::plugin_reply(id, ok, payload, len) }
        }

        /// Called by Swift plugins (any thread) to send an event.
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn nilk_plugin_emit(
            channel: *const ::core::ffi::c_char,
            event: *const ::core::ffi::c_char,
            payload: *const u8,
            len: usize,
        ) {
            // SAFETY: Swift passes NUL-terminated strings and `len`
            // readable bytes at `payload`, valid for the call.
            unsafe { $crate::plugin_emit(channel, event, payload, len) }
        }
    };
}

const LOG_SUBSYSTEM: &str = "dev.nilk";
/// Default text size, matching Nilk's default `TextStyle`.
const FONT_SIZE: f64 = 16.0;
/// Stands in for "no limit" in `sizeThatFits:`.
const UNBOUNDED: f64 = 1.0e7;

define_class!(
    /// The window's root view controller. Reports the root view's size and
    /// safe area to Rust whenever UIKit lays it out (launch, rotation,
    /// split view).
    // SAFETY:
    // - UIViewController can be subclassed; we only override
    //   `viewDidLayoutSubviews`, `didReceiveMemoryWarning` and
    //   `traitCollectionDidChange:`, calling `super` first, and add
    //   `nilkKeyboardWillChangeFrame:`.
    // - `NilkViewController` does not implement `Drop`.
    // - The class is main-thread-only, like UIViewController.
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "NilkViewController"]
    struct NilkViewController;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for NilkViewController {}

    impl NilkViewController {
        // SAFETY: `viewDidLayoutSubviews` takes no arguments and returns
        // void, matching this signature.
        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            // SAFETY: UIKit requires overrides to call the superclass.
            let () = unsafe { msg_send![super(self), viewDidLayoutSubviews] };
            nilk_core::ffi_guard("viewDidLayoutSubviews", (), || {
                if let Some(view) = self.view() {
                    relayout(window_metrics(&view));
                }
            });
        }

        // SAFETY: `didReceiveMemoryWarning` takes no arguments and returns
        // void, matching this signature.
        #[unsafe(method(didReceiveMemoryWarning))]
        fn did_receive_memory_warning(&self) {
            // SAFETY: UIKit requires overrides to call the superclass.
            let () = unsafe { msg_send![super(self), didReceiveMemoryWarning] };
            nilk_core::ffi_guard("didReceiveMemoryWarning", (), || {
                with_state("didReceiveMemoryWarning", |dom, b| dom.memory_warning(b));
            });
        }

        // SAFETY: `traitCollectionDidChange:` takes a nullable
        // `UITraitCollection` and returns void, matching this signature.
        // Deprecated in iOS 17 for trait registration, but still called.
        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(&self, previous: Option<&UITraitCollection>) {
            // SAFETY: UIKit requires overrides to call the superclass.
            let () = unsafe { msg_send![super(self), traitCollectionDidChange: previous] };
            nilk_core::ffi_guard("traitCollectionDidChange", (), || {
                let traits = self.traitCollection();
                set_color_scheme(color_scheme_of(&traits));
                set_text_scale(text_scale_of(&traits));
            });
        }

        // SAFETY: called by NSNotificationCenter with the notification
        // (`UIKeyboardWillChangeFrameNotification`, registered in `new`);
        // returns void, matching this signature.
        #[unsafe(method(nilkKeyboardWillChangeFrame:))]
        fn keyboard_will_change_frame(&self, note: &NSNotification) {
            nilk_core::ffi_guard("keyboardWillChangeFrame", (), || {
                if let Some(view) = self.view() {
                    set_keyboard(keyboard_inset(&view, note));
                }
            });
        }
    }
);

impl NilkViewController {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: `init` is a valid initialiser of UIViewController (it
        // calls `initWithNibName:bundle:` with nil, nil).
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: the selector is the method above, which takes the
        // notification; the center stops sending when `this` is freed.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &this,
                sel!(nilkKeyboardWillChangeFrame:),
                Some(UIKeyboardWillChangeFrameNotification),
                None,
            );
        }
        this
    }
}

/// How much of `view` the keyboard will cover, from its bottom edge, after
/// the change `note` announces: 0 when it hides.
fn keyboard_inset(view: &UIView, note: &NSNotification) -> f32 {
    let Some(info) = note.userInfo() else {
        return 0.0;
    };
    // SAFETY: the key is UIKit's constant; its value is an NSValue holding
    // the keyboard's end frame in screen coordinates (a CGRect).
    let frame: CGRect = unsafe {
        let Some(value) = info.objectForKey(UIKeyboardFrameEndUserInfoKey) else {
            return 0.0;
        };
        msg_send![&*value, CGRectValue]
    };
    // The window fills the screen: window coordinates are the screen's.
    let frame = view.convertRect_fromView(frame, None);
    let height = view.bounds().size.height;
    (height - frame.origin.y).clamp(0.0, height) as f32
}

/// Reports the keyboard's inset now, or right after the current call into
/// Rust if one is running.
fn set_keyboard(inset: f32) {
    let busy = STATE.with(|cell| cell.try_borrow_mut().is_err());
    if busy {
        DispatchQueue::main().exec_async(move || {
            nilk_core::ffi_guard("set_keyboard", (), || set_keyboard(inset));
        });
        return;
    }
    if STATE.with_borrow(Option::is_none) {
        return;
    }
    with_state("keyboardWillChangeFrame", |dom, b| {
        dom.set_keyboard_inset(b, inset);
        dom.flush(b);
    });
}

/// The size, scale and safe area of `view`.
fn window_metrics(view: &UIView) -> WindowMetrics {
    let bounds = view.bounds();
    let insets = view.safeAreaInsets();
    let scale = view.window().map_or(2.0, |w| w.screen().scale());
    WindowMetrics {
        size: Size {
            width: bounds.size.width as f32,
            height: bounds.size.height as f32,
        },
        scale: scale as f32,
        safe_area: EdgeInsets {
            left: insets.left as f32,
            top: insets.top as f32,
            right: insets.right as f32,
            bottom: insets.bottom as f32,
        },
    }
}

/// Light or dark, from a trait collection.
fn color_scheme_of(traits: &UITraitCollection) -> nilk_core::ColorScheme {
    // SAFETY: read on the main thread, where UIKit hands out trait
    // collections.
    let style = unsafe { traits.userInterfaceStyle() };
    if style == UIUserInterfaceStyle::Dark {
        nilk_core::ColorScheme::Dark
    } else {
        nilk_core::ColorScheme::Light
    }
}

/// The Dynamic Type text size of a trait collection, as a multiple of the
/// default size (1.0 at "Large").
fn text_scale_of(traits: &UITraitCollection) -> f32 {
    let metrics = UIFontMetrics::defaultMetrics();
    (metrics.scaledValueForValue_compatibleWithTraitCollection(100.0, Some(traits)) / 100.0) as f32
}

/// Applies a new Dynamic Type text size now, or right after the current
/// call into Rust if one is running: controls get new fonts here, texts
/// when the core sends their layouts again.
fn set_text_scale(scale: f32) {
    if TEXT_SCALE.get() == f64::from(scale) {
        return;
    }
    let busy = STATE.with(|cell| cell.try_borrow_mut().is_err());
    if busy {
        DispatchQueue::main().exec_async(move || {
            nilk_core::ffi_guard("set_text_scale", (), || set_text_scale(scale));
        });
        return;
    }
    TEXT_SCALE.set(f64::from(scale));
    if STATE.with_borrow(Option::is_none) {
        return;
    }
    with_state("traitCollectionDidChange", |dom, b| {
        for view in b.nodes.values() {
            match view {
                NativeView::Button { button, .. } => {
                    if let Some(title) = button.titleLabel() {
                        set_font(&title, FONT_SIZE);
                    }
                }
                NativeView::Field(field, style) => style.apply(field),
                _ => {}
            }
        }
        dom.set_text_scale(b, scale);
        dom.flush(b);
    });
}

/// Reports the system's light or dark mode now, or right after the
/// current call into Rust if one is running.
fn set_color_scheme(scheme: nilk_core::ColorScheme) {
    let busy = STATE.with(|cell| cell.try_borrow_mut().is_err());
    if busy {
        DispatchQueue::main().exec_async(move || {
            nilk_core::ffi_guard("set_color_scheme", (), || set_color_scheme(scheme));
        });
        return;
    }
    if STATE.with_borrow(Option::is_none) {
        return;
    }
    with_state("traitCollectionDidChange", |dom, b| {
        dom.set_color_scheme(b, scheme);
        dom.flush(b);
    });
}

/// Lays out for new window metrics now, or right after the current call
/// into Rust if one is running.
fn relayout(metrics: WindowMetrics) {
    navigation::set_safe_area(metrics.safe_area);
    let busy = STATE.with(|cell| cell.try_borrow_mut().is_err());
    if busy {
        DispatchQueue::main().exec_async(move || {
            nilk_core::ffi_guard("relayout", (), || relayout(metrics));
        });
        return;
    }
    with_state("relayout", |dom, b| {
        dom.set_window(b, metrics);
        dom.flush(b);
    });
}
define_class!(
    /// Target of a button's touch-up-inside events; forwards them, with the
    /// button's `NodeId`, to the `VirtualDom`.
    // SAFETY:
    // - NSObject has no subclassing requirements.
    // - `NilkPressTarget` does not implement `Drop`.
    // - The class is main-thread-only, matching how UIKit sends actions.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NilkPressTarget"]
    #[ivars = NodeId]
    struct PressTarget;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for PressTarget {}

    impl PressTarget {
        // SAFETY: the selector `onTap:` takes one object argument and returns
        // void, matching this signature.
        #[unsafe(method(onTap:))]
        fn on_tap(&self, _sender: Option<&AnyObject>) {
            let node = *self.ivars();
            nilk_core::ffi_guard("NilkPressTarget.onTap:", (), || {
                with_state("tap", |dom, b| {
                    dom.handle_event(b, node, Event::Press(PressEvent));
                });
            });
        }
    }
);

impl PressTarget {
    fn new(mtm: MainThreadMarker, node: NodeId) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(node);
        // SAFETY: `init` is NSObject's designated initialiser, and the ivars
        // have just been set.
        unsafe { msg_send![super(this), init] }
    }
}

/// A native view Rust owns, typed so each op knows which UIKit API to use.
enum NativeView {
    View(Retained<UIView>),
    Label(Retained<UILabel>),
    Button {
        button: Retained<UIButton>,
        /// Kept alive here because UIControl does not retain its targets.
        target: Option<Retained<PressTarget>>,
    },
    Image(ImageNode),
    /// A text field and the style its text and hint are drawn in.
    Field(Retained<UITextField>, Box<FieldStyle>),
    DatePicker(Retained<UIDatePicker>),
    /// Children go in `content`, which is as large as the content size.
    Scroll {
        scroll: Retained<UIScrollView>,
        content: Retained<UIView>,
    },
    /// `view` holds the navigation controller's view.
    Navigator {
        view: Retained<UIView>,
        stack: navigation::NavStack,
    },
    /// `view` (the content Rust lays out) is in `controller`'s view.
    Screen {
        view: Retained<UIView>,
        controller: Retained<navigation::ScreenController>,
    },
    /// `view` holds the tab bar controller's view.
    Tabs {
        view: Retained<UIView>,
        tabs: Retained<navigation::TabsController>,
    },
}

/// What `TextField::style` and its decoration set, kept to rebuild the
/// field's font when one part changes (or the Dynamic Type size does).
#[derive(Default)]
struct FieldStyle {
    style: TextStyle,
    hint: Option<String>,
    hint_color: Option<Color>,
}

impl FieldStyle {
    /// Draws `field`'s text and hint in this style.
    fn apply(&self, field: &UITextField) {
        let font = ui_font(&self.style);
        let color = match self.style.color {
            Some(c) => ui_color(c),
            None => UIColor::labelColor(),
        };
        let kern = NSNumber::numberWithDouble(f64::from(self.style.letter_spacing.unwrap_or(0.0)));
        // SAFETY: reading UIKit's constant attribute names (immutable
        // extern statics); each value has the type its attribute expects.
        let attributes = unsafe {
            NSDictionary::<NSString, AnyObject>::from_slices(
                &[
                    NSFontAttributeName,
                    NSForegroundColorAttributeName,
                    NSKernAttributeName,
                ],
                &[font.as_ref(), color.as_ref(), kern.as_ref()],
            )
        };
        // SAFETY: the keys are attribute names, the values their types.
        unsafe { field.setDefaultTextAttributes(&attributes) };
        match (&self.hint, self.hint_color) {
            (Some(hint), Some(c)) => {
                let color = ui_color(c);
                // SAFETY: as above.
                let attributes = unsafe {
                    NSDictionary::<NSString, AnyObject>::from_slices(
                        &[NSFontAttributeName, NSForegroundColorAttributeName],
                        &[font.as_ref(), color.as_ref()],
                    )
                };
                // SAFETY: as above.
                let placeholder = unsafe {
                    NSAttributedString::initWithString_attributes(
                        NSAttributedString::alloc(),
                        &NSString::from_str(hint),
                        Some(&attributes),
                    )
                };
                field.setAttributedPlaceholder(Some(&placeholder));
            }
            (hint, _) => field.setPlaceholder(hint.as_deref().map(NSString::from_str).as_deref()),
        }
    }
}

/// A node's [`EventTarget`] (UIKit doesn't retain targets or delegates)
/// and the gesture recognizers it serves.
struct Target {
    target: Retained<EventTarget>,
    recognizers: Vec<Retained<UIGestureRecognizer>>,
}

impl NativeView {
    fn as_view(&self) -> &UIView {
        match self {
            NativeView::View(v) => v,
            NativeView::Label(v) => v,
            NativeView::Button { button, .. } => button,
            NativeView::Image(i) => &i.view,
            NativeView::Field(f, _) => f,
            NativeView::DatePicker(p) => p,
            NativeView::Scroll { scroll, .. } => scroll,
            NativeView::Navigator { view, .. }
            | NativeView::Screen { view, .. }
            | NativeView::Tabs { view, .. } => view,
        }
    }
}

struct State {
    /// Keeps the window (and the view hierarchy) alive.
    window: Retained<UIWindow>,
    /// The window's root view controller: navigators' and tabs' parent.
    controller: Retained<UIViewController>,
    /// The root view controller's view; the root view fills it.
    container: Retained<UIView>,
    /// Measures text the way `Text` labels lay it out.
    sizing_label: Retained<UILabel>,
    nodes: HashMap<NodeId, NativeView>,
    decorations: HashMap<NodeId, Decor>,
    /// Clip shapes and shader masks, redrawn when the frame changes.
    masks: HashMap<NodeId, Mask>,
    targets: HashMap<NodeId, Target>,
    dom: VirtualDom,
}

/// A view's decoration, kept to update what depends on its size (circle
/// radius, gradient layer, shadow path) when its frame changes.
struct Decor {
    decoration: BoxDecoration,
    gradient: Option<Retained<CAGradientLayer>>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// The deep link that starts the app, from `nilk_open_url` before
    /// `nilk_start`.
    static LINK: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The Dynamic Type text size, as a multiple of the default: every
    /// font size is multiplied by it.
    static TEXT_SCALE: Cell<f64> = const { Cell::new(1.0) };
    /// The app's own fonts, from the bundle's `nilk/fonts.tsv` (written
    /// by `cargo nilk`; Info.plist's `UIAppFonts` registers the files).
    static APP_FONTS: Vec<nilk_core::fonts::FontFace> = app_fonts();
}

fn app_fonts() -> Vec<nilk_core::fonts::FontFace> {
    let manifest = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(nilk_core::fonts::MANIFEST)));
    manifest
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| nilk_core::fonts::parse_manifest(&text))
        .unwrap_or_default()
}

/// `size` (a font size) at the Dynamic Type text size.
fn scaled(size: f64) -> f64 {
    size * TEXT_SCALE.get()
}

/// `style`'s font size at the Dynamic Type text size, capped by its
/// `max_font_scale`.
fn styled_size(style: &TextStyle) -> f64 {
    let size = style.font_size.map_or(FONT_SIZE, f64::from);
    size * f64::from(style.font_scale(TEXT_SCALE.get() as f32))
}

fn init_logging() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        #[cfg(feature = "oslog")]
        let result = oslog::OsLogger::new(LOG_SUBSYSTEM)
            .level_filter(log::LevelFilter::Debug)
            .init();
        #[cfg(not(feature = "oslog"))]
        let result =
            log::set_logger(&StderrLogger).map(|()| log::set_max_level(log::LevelFilter::Debug));
        if result.is_ok() {
            nilk_core::install_panic_hook();
        }
    });
}

/// Fallback when the `oslog` feature is off: plain stderr, which the Xcode
/// console shows (Console.app does not).
#[cfg(not(feature = "oslog"))]
struct StderrLogger;

#[cfg(not(feature = "oslog"))]
impl log::Log for StderrLogger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        eprintln!(
            "[{LOG_SUBSYSTEM}] {} {}: {}",
            record.level(),
            record.target(),
            record.args()
        );
    }
    fn flush(&self) {}
}

/// Runs `f` with the `VirtualDom` and a backend. Panics (caught by the
/// caller's `ffi_guard`) off the main thread.
fn with_state(what: &str, f: impl FnOnce(&mut VirtualDom, &mut IosBackend<'_>)) {
    let mtm = MainThreadMarker::new().expect("Nilk entry point called off the main thread");
    STATE.with(|cell| {
        // Entry points run from the main run loop, never inside each other;
        // try_borrow_mut turns a violation into a logged panic.
        let mut guard = cell
            .try_borrow_mut()
            .expect("re-entrant call into nilk state");
        let Some(State {
            controller,
            container,
            sizing_label,
            nodes,
            decorations,
            masks,
            targets,
            dom,
            ..
        }) = guard.as_mut()
        else {
            log::warn!("{what} after nilk_stop; ignoring");
            return;
        };
        let mut backend = IosBackend {
            mtm,
            root: controller,
            container,
            sizing_label,
            nodes,
            decorations,
            masks,
            targets,
        };
        f(dom, &mut backend);
    });
}

/// Implementation of `nilk_start(scene)`.
#[doc(hidden)]
pub fn start(scene: *mut c_void, root: impl Into<Widget>) {
    init_logging();
    nilk_core::ffi_guard("nilk_start", (), || {
        let mtm = MainThreadMarker::new().expect("nilk_start called off the main thread");
        log::info!("nilk_start: mounting app");

        // SAFETY: Swift passes `Unmanaged.passUnretained(windowScene)
        // .toOpaque()`, a valid pointer to a live UIWindowScene for the
        // duration of this call. `retain` takes our own +1 reference.
        let scene = unsafe { Retained::retain(scene.cast::<UIWindowScene>()) }
            .expect("nilk_start: scene pointer is null");

        // A reconnecting scene replaces any previous state.
        STATE.with_borrow_mut(|s| *s = None);

        let window = UIWindow::initWithWindowScene(UIWindow::alloc(mtm), &scene);
        let controller = NilkViewController::new(mtm);
        let container = controller.view().expect("view controller has no view");
        container.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        window.setRootViewController(Some(&controller));

        // A first guess (the screen); viewDidLayoutSubviews reports the
        // real size and safe area before anything is drawn.
        let screen = scene.screen();
        let bounds = screen.bounds();
        let first = WindowMetrics {
            size: Size {
                width: bounds.size.width as f32,
                height: bounds.size.height as f32,
            },
            scale: screen.scale() as f32,
            safe_area: EdgeInsets::ZERO,
        };
        let scheme = color_scheme_of(&scene.traitCollection());
        let text_scale = text_scale_of(&scene.traitCollection());
        TEXT_SCALE.set(f64::from(text_scale));

        STATE.with_borrow_mut(|s| {
            *s = Some(State {
                window: window.clone(),
                controller: Retained::into_super(controller.clone()),
                container,
                sizing_label: new_label(mtm),
                nodes: HashMap::new(),
                decorations: HashMap::new(),
                masks: HashMap::new(),
                targets: HashMap::new(),
                dom: VirtualDom::new(root),
            })
        });
        with_state("nilk_start", |dom, b| {
            dom.set_window(b, first);
            // Before the first render, so it has the right colors.
            dom.set_color_scheme(b, scheme);
            dom.set_text_scale(b, text_scale);
            if let Some(url) = LINK.with_borrow_mut(Option::take) {
                dom.open_url(b, &url);
            }
            dom.rebuild(b);
        });
        window.makeKeyAndVisible();
    });
}

/// Implementation of `nilk_open_url(url)`.
///
/// # Safety
/// `url` is null or NUL-terminated.
#[doc(hidden)]
pub unsafe fn open_url(url: *const std::ffi::c_char) {
    if url.is_null() {
        return;
    }
    // SAFETY: forwarded from the caller.
    let url = unsafe { std::ffi::CStr::from_ptr(url) }
        .to_string_lossy()
        .into_owned();
    nilk_core::ffi_guard("nilk_open_url", (), || {
        log::info!("nilk_open_url: {}", nilk_core::debug::redact_url(&url));
        if STATE.with_borrow(Option::is_none) {
            LINK.with_borrow_mut(|l| *l = Some(url));
            return;
        }
        with_state("nilk_open_url", |dom, b| dom.open_url(b, &url));
    });
}

/// Runs a flush requested by `Backend::request_flush`.
fn flush() {
    nilk_core::ffi_guard("flush", (), || with_state("flush", |dom, b| dom.flush(b)));
}

/// Implementation of `nilk_app_state(state)`.
#[doc(hidden)]
pub fn app_state(state: i32) {
    nilk_core::ffi_guard("nilk_app_state", (), || {
        let state = match state {
            0 => nilk_core::AppState::Active,
            1 => nilk_core::AppState::Inactive,
            _ => nilk_core::AppState::Background,
        };
        with_state("nilk_app_state", |dom, b| {
            dom.set_app_state(b, state);
            dom.flush(b);
        });
    });
}

// ---------------------------------------------------------------------------
// Plugins

/// `NilkPluginInvoke` in nilk.h: delivers a call to Swift.
pub type PluginInvoke = extern "C" fn(
    channel: *const std::ffi::c_char,
    method: *const std::ffi::c_char,
    id: u64,
    args: *const u8,
    len: usize,
);

struct IosNative(PluginInvoke);

impl nilk_core::plugin::Native for IosNative {
    fn call(
        &self,
        hub: &std::sync::Arc<nilk_core::plugin::Hub>,
        request: nilk_core::plugin::Request,
    ) {
        let (Ok(channel), Ok(method)) = (
            std::ffi::CString::new(request.channel),
            std::ffi::CString::new(request.method),
        ) else {
            hub.reply(
                request.id,
                Err(nilk_core::plugin::PluginError::new(
                    "encode",
                    "NUL in a channel or method name",
                )),
            );
            return;
        };
        (self.0)(
            channel.as_ptr(),
            method.as_ptr(),
            request.id,
            request.args.as_ptr(),
            request.args.len(),
        );
    }
}

/// Implementation of `nilk_plugins_init(invoke)`.
#[doc(hidden)]
pub fn plugins_init(invoke: PluginInvoke) {
    nilk_core::plugin::set_global_hub(Some(nilk_core::plugin::Hub::new(IosNative(invoke))));
}

/// Copies `len` bytes at `ptr` (none if null).
///
/// # Safety
/// `ptr` is null or points to `len` readable bytes.
unsafe fn bytes(ptr: *const u8, len: usize) -> Vec<u8> {
    if ptr.is_null() || len == 0 {
        Vec::new()
    } else {
        // SAFETY: the caller guarantees `len` readable bytes at `ptr`.
        unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
    }
}

/// Implementation of `nilk_plugin_reply`.
///
/// # Safety
/// `payload` is null or points to `len` readable bytes.
#[doc(hidden)]
pub unsafe fn plugin_reply(id: u64, ok: bool, payload: *const u8, len: usize) {
    // SAFETY: forwarded from the caller.
    let data = unsafe { bytes(payload, len) };
    nilk_core::ffi_guard("nilk_plugin_reply", (), || {
        let Some(hub) = nilk_core::plugin::global_hub() else {
            return;
        };
        let result = if ok {
            Ok(data)
        } else {
            let (code, message): (String, String) = nilk_core::plugin::decode(&data)
                .unwrap_or_else(|e| ("exception".into(), format!("unreadable error: {e}")));
            Err(nilk_core::plugin::PluginError::new(code, message))
        };
        hub.reply(id, result);
    });
}

/// Implementation of `nilk_plugin_emit`.
///
/// # Safety
/// `channel` and `event` are NUL-terminated; `payload` is null or points to
/// `len` readable bytes.
#[doc(hidden)]
pub unsafe fn plugin_emit(
    channel: *const std::ffi::c_char,
    event: *const std::ffi::c_char,
    payload: *const u8,
    len: usize,
) {
    if channel.is_null() || event.is_null() {
        return;
    }
    // SAFETY: forwarded from the caller.
    let (channel, event, data) = unsafe {
        (
            std::ffi::CStr::from_ptr(channel)
                .to_string_lossy()
                .into_owned(),
            std::ffi::CStr::from_ptr(event)
                .to_string_lossy()
                .into_owned(),
            bytes(payload, len),
        )
    };
    nilk_core::ffi_guard("nilk_plugin_emit", (), || {
        if let Some(hub) = nilk_core::plugin::global_hub() {
            hub.emit(&channel, &event, data);
        }
    });
}

/// Implementation of `nilk_stop()`.
#[doc(hidden)]
pub fn stop() {
    nilk_core::ffi_guard("nilk_stop", (), || {
        with_state("nilk_stop", |dom, b| dom.unmount(b));
        if let Some(state) = STATE.with_borrow_mut(Option::take) {
            log::info!("nilk_stop: {} views left", state.nodes.len());
            state.window.setHidden(true);
        }
    });
}

/// [`Backend`] over UIKit. Holding a `MainThreadMarker` makes it `!Send`.
struct IosBackend<'a> {
    mtm: MainThreadMarker,
    root: &'a UIViewController,
    container: &'a UIView,
    sizing_label: &'a UILabel,
    nodes: &'a mut HashMap<NodeId, NativeView>,
    decorations: &'a mut HashMap<NodeId, Decor>,
    masks: &'a mut HashMap<NodeId, Mask>,
    targets: &'a mut HashMap<NodeId, Target>,
}

impl IosBackend<'_> {
    fn node(&self, id: NodeId) -> &NativeView {
        self.nodes
            .get(&id)
            .unwrap_or_else(|| panic!("unknown node {id}"))
    }

    /// The view `id`'s children go in.
    fn view(&self, id: NodeId) -> Retained<UIView> {
        match self.node(id) {
            NativeView::Scroll { content, .. } => content.clone(),
            other => {
                let v: &UIView = other.as_view();
                v.retain()
            }
        }
    }

    /// `node`'s event target, made on first use.
    fn target(&mut self, node: NodeId) -> Retained<EventTarget> {
        let mtm = self.mtm;
        self.targets
            .entry(node)
            .or_insert_with(|| Target {
                target: EventTarget::new(mtm, node),
                recognizers: Vec::new(),
            })
            .target
            .clone()
    }

    /// Makes `view`'s gesture recognizers match what `node` listens to.
    fn update_gestures(&mut self, node: NodeId, view: &UIView) {
        let mtm = self.mtm;
        let Some(t) = self.targets.get_mut(&node) else {
            return;
        };
        for r in t.recognizers.drain(..) {
            view.removeGestureRecognizer(&r);
        }
        let mask = t.target.mask();
        let target: &AnyObject = &t.target;
        // SAFETY (each `initWithTarget_action`): the selectors are actions
        // `EventTarget` implements, taking the recognizer. Recognizers
        // don't retain their target; `t` keeps it, and they are removed
        // before it is released.
        let double = (mask & bits::DOUBLE_TAP != 0).then(|| {
            let r = unsafe {
                UITapGestureRecognizer::initWithTarget_action(
                    UITapGestureRecognizer::alloc(mtm),
                    Some(target),
                    Some(sel!(onDoubleTap:)),
                )
            };
            r.setNumberOfTapsRequired(2);
            r
        });
        if mask & bits::TAP != 0 {
            let r = unsafe {
                UITapGestureRecognizer::initWithTarget_action(
                    UITapGestureRecognizer::alloc(mtm),
                    Some(target),
                    Some(sel!(onTap:)),
                )
            };
            if let Some(d) = &double {
                r.requireGestureRecognizerToFail(d);
            }
            t.recognizers.push(Retained::into_super(r));
        }
        if let Some(d) = double {
            t.recognizers.push(Retained::into_super(d));
        }
        if mask & bits::LONG_PRESS != 0 {
            let r = unsafe {
                UILongPressGestureRecognizer::initWithTarget_action(
                    UILongPressGestureRecognizer::alloc(mtm),
                    Some(target),
                    Some(sel!(onLongPress:)),
                )
            };
            t.recognizers.push(Retained::into_super(r));
        }
        if mask & bits::PANS != 0 {
            let r = unsafe {
                UIPanGestureRecognizer::initWithTarget_action(
                    UIPanGestureRecognizer::alloc(mtm),
                    Some(target),
                    Some(sel!(onPan:)),
                )
            };
            t.recognizers.push(Retained::into_super(r));
        }
        for r in &t.recognizers {
            view.addGestureRecognizer(r);
        }
    }
}

/// The [`bits`] of an event kind an [`EventTarget`] reports.
fn event_bit(kind: EventKind) -> Option<u32> {
    Some(match kind {
        EventKind::Tap => bits::TAP,
        EventKind::DoubleTap => bits::DOUBLE_TAP,
        EventKind::LongPress => bits::LONG_PRESS,
        EventKind::PanStart => bits::PAN_START,
        EventKind::PanUpdate => bits::PAN_UPDATE,
        EventKind::PanEnd => bits::PAN_END,
        EventKind::TextChanged => bits::TEXT_CHANGED,
        EventKind::TextSubmitted => bits::TEXT_SUBMITTED,
        EventKind::Scroll => bits::SCROLL,
        EventKind::ImageLoad => bits::IMAGE,
        EventKind::DateChange => bits::DATE_CHANGED,
        EventKind::TimeChange => bits::TIME_CHANGED,
        _ => return None,
    })
}

/// A label configured like every `Text` (and the sizing label).
fn new_label(mtm: MainThreadMarker) -> Retained<UILabel> {
    let label = UILabel::new(mtm);
    label.setTextAlignment(NSTextAlignment::Natural);
    label.setNumberOfLines(0);
    set_font(&label, FONT_SIZE);
    label
}

/// `sizeThatFits:` for at most `max_width` (rounded up to whole points,
/// as UIKit lays out).
fn fit(view: &UIView, max_width: Option<f32>) -> Size {
    let limit = CGSize::new(max_width.map_or(UNBOUNDED, f64::from), UNBOUNDED);
    let mut size = view.sizeThatFits(limit);
    // Some controls (a date picker) answer zero: they size themselves with
    // Auto Layout.
    if size.width == 0.0 || size.height == 0.0 {
        size = view.intrinsicContentSize();
    }
    let width = max_width.map_or(size.width, |m| size.width.min(f64::from(m)));
    Size {
        width: width.ceil() as f32,
        height: size.height.ceil() as f32,
    }
}

/// `g` as a layer, without its frame (see [`place_gradient`]).
fn gradient_layer(g: &Gradient) -> Retained<CAGradientLayer> {
    let gl = CAGradientLayer::new();
    let colors: Vec<Retained<CGColor>> = g.colors().iter().map(|&c| cg_color(c)).collect();
    let objects: Vec<&AnyObject> = colors
        .iter()
        .map(|c| AsRef::<AnyObject>::as_ref(&**c))
        .collect();
    let array = NSArray::from_slice(&objects);
    // SAFETY: `colors` takes an array of CGColors.
    unsafe { gl.setColors(Some(&array)) };
    // A partial sweep squeezes the stops into its arc.
    let arc = match g {
        Gradient::Sweep(s) => (s.end_angle - s.start_angle) / 360.0,
        _ => 1.0,
    };
    let stops: Vec<Retained<NSNumber>> = g
        .resolved_stops()
        .iter()
        .map(|&s| NSNumber::numberWithDouble(f64::from(s * arc)))
        .collect();
    gl.setLocations(Some(&NSArray::from_retained_slice(&stops)));
    match g {
        Gradient::Linear(g) => {
            gl.setStartPoint(unit_point(g.begin));
            gl.setEndPoint(unit_point(g.end));
        }
        // SAFETY: Core Animation's constant strings, always valid.
        Gradient::Radial(_) => gl.setType(unsafe { kCAGradientLayerRadial }),
        // SAFETY: as above.
        Gradient::Sweep(_) => gl.setType(unsafe { kCAGradientLayerConic }),
    }
    gl
}

/// Sizes a [`gradient_layer`] to `bounds`; radial and sweep points depend
/// on the size.
fn place_gradient(gl: &CAGradientLayer, g: &Gradient, bounds: CGRect) {
    gl.setFrame(bounds);
    let (w, h) = (bounds.size.width.max(1.0), bounds.size.height.max(1.0));
    match g {
        Gradient::Radial(r) => {
            let c = unit_point(r.center);
            let radius = f64::from(r.radius) * w.min(h);
            gl.setStartPoint(c);
            gl.setEndPoint(CGPoint::new(c.x + radius / w, c.y + radius / h));
        }
        Gradient::Sweep(s) => {
            let c = unit_point(s.center);
            let a = f64::from(s.start_angle).to_radians();
            gl.setStartPoint(c);
            // The direction of the start angle, in points.
            gl.setEndPoint(CGPoint::new(c.x + a.cos() / w, c.y + a.sin() / h));
        }
        Gradient::Linear(_) => {}
    }
}

/// A view's layer mask, redrawn when its frame changes.
enum Mask {
    Shape(ClipShape),
    /// `StyleProp::ShaderMask`: the gradient's alpha.
    Gradient(Gradient),
}

/// Sets `view`'s layer mask to `mask` at the view's current size.
fn apply_mask(view: &UIView, mask: &Mask) {
    match mask {
        Mask::Shape(shape) => mask_to(view, shape),
        Mask::Gradient(g) => {
            let gl = gradient_layer(g);
            place_gradient(&gl, g, view.bounds());
            // SAFETY: the mask is a fresh layer used by this one only.
            unsafe { view.layer().setMask(Some(&gl)) };
        }
    }
}

/// Masks `view` (and its subviews) to `shape` at the view's current size.
fn mask_to(view: &UIView, shape: &ClipShape) {
    let size = view.bounds().size;
    let (w, h) = (size.width, size.height);
    let mask = CAShapeLayer::new();
    match shape {
        ClipShape::Oval => {
            let rect = CGRect::new(CGPoint::new(0.0, 0.0), size);
            // SAFETY: a null transform is allowed.
            let path = unsafe { CGPath::with_ellipse_in_rect(rect, std::ptr::null()) };
            mask.setPath(Some(&path));
        }
        ClipShape::Path(p) if p.verbs.is_empty() => {
            let rect = CGRect::new(CGPoint::new(0.0, 0.0), size);
            // SAFETY: as above.
            let path = unsafe { CGPath::with_rect(rect, std::ptr::null()) };
            mask.setPath(Some(&path));
        }
        ClipShape::Path(p) => {
            let path = CGMutablePath::new();
            let m = Some(&*path);
            let x = |v: f32| f64::from(v) * w;
            let y = |v: f32| f64::from(v) * h;
            for verb in &p.verbs {
                // SAFETY: each call adds to the path we own, with a null
                // (allowed) transform.
                unsafe {
                    match *verb {
                        PathVerb::MoveTo(a, b) => {
                            CGMutablePath::move_to_point(m, std::ptr::null(), x(a), y(b))
                        }
                        PathVerb::LineTo(a, b) => {
                            CGMutablePath::add_line_to_point(m, std::ptr::null(), x(a), y(b))
                        }
                        PathVerb::QuadTo(c, d, a, b) => CGMutablePath::add_quad_curve_to_point(
                            m,
                            std::ptr::null(),
                            x(c),
                            y(d),
                            x(a),
                            y(b),
                        ),
                        PathVerb::CubicTo(c, d, e, f, a, b) => CGMutablePath::add_curve_to_point(
                            m,
                            std::ptr::null(),
                            x(c),
                            y(d),
                            x(e),
                            y(f),
                            x(a),
                            y(b),
                        ),
                        PathVerb::Close => CGMutablePath::close_subpath(m),
                    }
                }
            }
            mask.setPath(Some(&path));
        }
    }
    // SAFETY: the mask is a fresh layer used by this one only.
    unsafe { view.layer().setMask(Some(&mask)) };
}

/// An alignment (-1..1 across the box) in a layer's unit coordinates.
fn unit_point(a: Alignment) -> CGPoint {
    CGPoint::new(f64::from(a.x + 1.0) / 2.0, f64::from(a.y + 1.0) / 2.0)
}

/// Places `view` at `r` in its superview. Bounds and centre rather than
/// `frame`, which is undefined while the layer has a transform; the bounds
/// keep their origin (a scroll view's offset).
fn place(view: &UIView, r: Rect) {
    let mut bounds = view.bounds();
    bounds.size = CGSize::new(r.width.into(), r.height.into());
    view.setBounds(bounds);
    view.setCenter(CGPoint::new(
        f64::from(r.x + r.width / 2.0) as _,
        f64::from(r.y + r.height / 2.0) as _,
    ));
}

/// `t` as a Core Animation transform: scaled, then rotated, then moved,
/// around the layer's centre (its anchor point).
fn ca_transform(t: &ViewTransform) -> CATransform3D {
    let rad = |deg: f32| f64::from(deg).to_radians() as _;
    let mut m = CATransform3D::new_translation(t.translate_x.into(), t.translate_y.into(), 0.0);
    if t.rotate_x != 0.0 || t.rotate_y != 0.0 {
        // Perspective, about as far as Android's camera distance.
        m.m34 = -1.0 / 1000.0;
    }
    m.rotate(rad(t.rotate), 0.0, 0.0, 1.0)
        .rotate(rad(t.rotate_x), 1.0, 0.0, 0.0)
        .rotate(rad(t.rotate_y), 0.0, 1.0, 0.0)
        .scale(t.scale_x.into(), t.scale_y.into(), 1.0)
}

/// Rounds `layer`'s corners. Core Animation rounds the masked corners with
/// one radius: corners with a radius get the largest one.
fn round_corners(layer: &CALayer, r: BorderRadius) {
    let mut corners = CACornerMask::empty();
    for (radius, corner) in [
        (r.top_left, CACornerMask::LayerMinXMinYCorner),
        (r.top_right, CACornerMask::LayerMaxXMinYCorner),
        (r.bottom_right, CACornerMask::LayerMaxXMaxYCorner),
        (r.bottom_left, CACornerMask::LayerMinXMaxYCorner),
    ] {
        if radius > 0.0 {
            corners |= corner;
        }
    }
    if !r.is_uniform() {
        log::debug!("different corner radii are drawn with the largest");
    }
    layer.setCornerRadius(f64::from(r.max()) as _);
    layer.setMaskedCorners(corners);
}

fn cg_color(c: Color) -> Retained<CGColor> {
    // SAFETY: a plain getter of a freshly created UIColor, on the main
    // thread (we only build decorations there).
    unsafe { ui_color(c).CGColor() }
}

/// Paints `d` with `view`'s layer: background color, corner radius, a
/// uniform border, the first shadow, and a gradient sublayer. Returns what
/// must follow the view's size (`None`: nothing is painted).
fn apply_decoration(view: &UIView, d: &BoxDecoration) -> Option<Decor> {
    let layer = view.layer();
    let empty = d.is_empty();
    let fill = if d.gradient.is_none() { d.color } else { None };
    view.setBackgroundColor(fill.map(ui_color).as_deref());
    round_corners(&layer, d.border_radius.unwrap_or_default());

    let border = d.border.unwrap_or_default();
    let sides = [border.top, border.right, border.bottom, border.left];
    let widest = sides.iter().map(|s| s.width).fold(0.0, f32::max);
    if !border.is_uniform() {
        log::debug!("uneven borders are drawn with the widest side's width and color");
    }
    let side = sides
        .iter()
        .find(|s| s.width == widest)
        .copied()
        .unwrap_or(border.top);
    layer.setBorderWidth(f64::from(widest) as _);
    layer.setBorderColor(Some(&cg_color(side.color)));

    match d.box_shadow.first() {
        Some(s) => {
            if d.box_shadow.len() > 1 {
                log::debug!("only the first BoxShadow is drawn on iOS");
            }
            layer.setMasksToBounds(false);
            layer.setShadowColor(Some(&cg_color(s.color.with_opacity(1.0))));
            layer.setShadowOpacity(f32::from(s.color.alpha()) / 255.0);
            layer.setShadowOffset(CGSize::new(s.offset.dx.into(), s.offset.dy.into()));
            // Flutter's blur radius is about twice Core Animation's.
            layer.setShadowRadius(f64::from(s.blur_radius / 2.0) as _);
        }
        None => layer.setShadowOpacity(0.0),
    }

    let gradient = d
        .gradient
        .as_ref()
        .filter(|g| !g.colors().is_empty())
        .map(|g| {
            let gl = gradient_layer(g);
            layer.insertSublayer_atIndex(&gl, 0);
            gl
        });

    (!empty).then(|| Decor {
        decoration: d.clone(),
        gradient,
    })
}

/// Updates the size-dependent parts of a decoration for `view`'s bounds.
fn layout_decoration(view: &UIView, decor: &Decor) {
    let layer = view.layer();
    let bounds = view.bounds();
    let d = &decor.decoration;
    if d.shape == BoxShape::Circle {
        layer.setCornerRadius(bounds.size.width.min(bounds.size.height) / 2.0);
        layer.setMaskedCorners(CACornerMask::all());
    }
    if let (Some(g), Some(gradient)) = (&decor.gradient, &d.gradient) {
        place_gradient(g, gradient, bounds);
        g.setCornerRadius(layer.cornerRadius());
        g.setMaskedCorners(layer.maskedCorners());
    }
    if let Some(s) = d.box_shadow.first() {
        // The shadow's shape, grown by the spread.
        let spread = f64::from(s.spread_radius);
        let rect = CGRect::new(
            CGPoint::new(-spread, -spread),
            CGSize::new(
                bounds.size.width + 2.0 * spread,
                bounds.size.height + 2.0 * spread,
            ),
        );
        let radius = (layer.cornerRadius() + spread).max(0.0);
        // SAFETY: a valid rect and radii no larger than half its sides
        // (clamped), no transform.
        let path = unsafe {
            let r = radius
                .min(rect.size.width / 2.0)
                .min(rect.size.height / 2.0)
                .max(0.0);
            CGPath::with_rounded_rect(rect, r, r, std::ptr::null())
        };
        layer.setShadowPath(Some(&path));
    }
}

fn ui_color(c: Color) -> Retained<UIColor> {
    UIColor::colorWithRed_green_blue_alpha(
        f64::from(c.red()) / 255.0,
        f64::from(c.green()) / 255.0,
        f64::from(c.blue()) / 255.0,
        f64::from(c.alpha()) / 255.0,
    )
}

/// The font for `style`: the system font (or `font_family`) at its size,
/// weight and slant.
fn ui_font(style: &TextStyle) -> Retained<UIFont> {
    let size = styled_size(style);
    let weight = style.font_weight.unwrap_or(FontWeight::NORMAL).0;
    let bold = weight >= 600;
    let mut traits = UIFontDescriptorSymbolicTraits::empty();
    if style.font_style == Some(FontStyle::Italic) {
        traits |= UIFontDescriptorSymbolicTraits::TraitItalic;
    }
    let app_face = style.font_family.as_deref().and_then(|family| {
        let italic = style.font_style == Some(FontStyle::Italic);
        APP_FONTS.with(|faces| {
            nilk_core::fonts::closest(faces, family, weight, italic).map(|f| {
                // UIKit slants or bolds what the face lacks (below).
                if italic && !f.italic {
                    traits |= UIFontDescriptorSymbolicTraits::TraitItalic;
                } else {
                    traits.remove(UIFontDescriptorSymbolicTraits::TraitItalic);
                }
                if weight >= f.weight + 200 {
                    traits |= UIFontDescriptorSymbolicTraits::TraitBold;
                }
                f.postscript_name.clone()
            })
        })
    });
    let font = match (&style.font_family, app_face) {
        (_, Some(name)) => UIFont::fontWithName_size(&NSString::from_str(&name), size)
            .unwrap_or_else(|| UIFont::systemFontOfSize(size)),
        (Some(family), None) => {
            if bold {
                traits |= UIFontDescriptorSymbolicTraits::TraitBold;
            }
            UIFont::fontWithName_size(&NSString::from_str(family), size)
                .unwrap_or_else(|| UIFont::systemFontOfSize(size))
        }
        (None, None) => {
            // SAFETY: reading UIKit's constant weight values (immutable
            // extern statics).
            let w = unsafe {
                match weight {
                    0..=149 => UIFontWeightUltraLight,
                    150..=249 => UIFontWeightThin,
                    250..=349 => UIFontWeightLight,
                    350..=449 => UIFontWeightRegular,
                    450..=549 => UIFontWeightMedium,
                    550..=649 => UIFontWeightSemibold,
                    650..=749 => UIFontWeightBold,
                    750..=849 => UIFontWeightHeavy,
                    _ => UIFontWeightBlack,
                }
            };
            UIFont::systemFontOfSize_weight(size, w)
        }
    };
    if traits.is_empty() {
        return font;
    }
    // SAFETY: plain getters of the font's (non-null) descriptor and its
    // traits; the bindings mark them unsafe only for their nullability.
    let (descriptor, current) = unsafe {
        let d = font.fontDescriptor();
        let t = d.symbolicTraits();
        (d, t)
    };
    match descriptor.fontDescriptorWithSymbolicTraits(current | traits) {
        Some(d) => UIFont::fontWithDescriptor_size(&d, size),
        None => font,
    }
}

/// `layout` as an attributed string: each run with its effective font,
/// color, letter spacing and decoration; the paragraph's line height.
fn attributed(layout: &TextLayout) -> Retained<NSMutableAttributedString> {
    let out = NSMutableAttributedString::new();
    for run in &layout.runs {
        let style = layout.run_style(run);
        let piece = NSMutableAttributedString::initWithString(
            NSMutableAttributedString::alloc(),
            &NSString::from_str(&run.text),
        );
        let range = NSRange::new(0, piece.length());
        let add = |name: &NSString, value: &AnyObject| {
            // SAFETY: each value has the type its attribute expects (UIFont,
            // UIColor, NSNumber).
            unsafe { piece.addAttribute_value_range(name, value, range) };
        };
        // SAFETY (each block below): reading UIKit's constant attribute
        // names (immutable extern statics).
        add(unsafe { NSFontAttributeName }, ui_font(&style).as_ref());
        if let Some(c) = style.color {
            add(
                unsafe { NSForegroundColorAttributeName },
                ui_color(c).as_ref(),
            );
        }
        if let Some(k) = style.letter_spacing {
            let kern = NSNumber::numberWithDouble(f64::from(k));
            add(unsafe { NSKernAttributeName }, kern.as_ref());
        }
        if let Some(w) = style.word_spacing {
            // Kerning after each space: UIKit has no word spacing.
            let kern =
                NSNumber::numberWithDouble(f64::from(style.letter_spacing.unwrap_or(0.0) + w));
            let mut at = 0;
            for c in run.text.chars() {
                if c == ' ' {
                    // SAFETY: as `add`; the range is one UTF-16 unit inside the piece.
                    unsafe {
                        piece.addAttribute_value_range(
                            NSKernAttributeName,
                            kern.as_ref(),
                            NSRange::new(at, 1),
                        )
                    };
                }
                at += c.len_utf16();
            }
        }
        if let Some(d) = style.decoration {
            let line = NSNumber::numberWithInteger(underline_style(style.decoration_style).0);
            let color = style.decoration_color.map(ui_color);
            if d.underline() {
                add(unsafe { NSUnderlineStyleAttributeName }, line.as_ref());
                if let Some(c) = &color {
                    add(unsafe { NSUnderlineColorAttributeName }, c.as_ref());
                }
            }
            if d.line_through() {
                add(unsafe { NSStrikethroughStyleAttributeName }, line.as_ref());
                if let Some(c) = &color {
                    add(unsafe { NSStrikethroughColorAttributeName }, c.as_ref());
                }
            }
        }
        if let Some(sh) = style.shadow {
            let shadow = NSShadow::new();
            shadow.setShadowOffset(CGSize::new(
                f64::from(sh.offset.dx),
                f64::from(sh.offset.dy),
            ));
            shadow.setShadowBlurRadius(f64::from(sh.blur_radius));
            // SAFETY: an NSShadow's color is a UIColor on iOS.
            unsafe { shadow.setShadowColor(Some(ui_color(sh.color).as_ref())) };
            add(unsafe { NSShadowAttributeName }, shadow.as_ref());
        }
        out.appendAttributedString(&piece);
    }
    if let Some(height) = layout.style.height {
        let line = f64::from(height) * styled_size(&layout.style);
        let paragraph = NSMutableParagraphStyle::new();
        paragraph.setMinimumLineHeight(line);
        paragraph.setMaximumLineHeight(line);
        paragraph.setAlignment(text_alignment(layout.align));
        paragraph.setLineBreakMode(line_break_mode(layout));
        let range = NSRange::new(0, out.length());
        // SAFETY: the paragraph style attribute takes an NSParagraphStyle;
        // the name is a constant.
        unsafe {
            out.addAttribute_value_range(NSParagraphStyleAttributeName, paragraph.as_ref(), range)
        };
    }
    out
}

/// UIKit's line for a decoration style. It has no wavy line: a solid one.
fn underline_style(style: Option<TextDecorationStyle>) -> NSUnderlineStyle {
    match style {
        Some(TextDecorationStyle::Double) => NSUnderlineStyle::Double,
        Some(TextDecorationStyle::Dotted) => {
            NSUnderlineStyle(NSUnderlineStyle::Single.0 | NSUnderlineStyle::PatternDot.0)
        }
        Some(TextDecorationStyle::Dashed) => {
            NSUnderlineStyle(NSUnderlineStyle::Single.0 | NSUnderlineStyle::PatternDash.0)
        }
        _ => NSUnderlineStyle::Single,
    }
}

fn text_alignment(align: TextAlign) -> NSTextAlignment {
    match align {
        TextAlign::Left => NSTextAlignment::Left,
        TextAlign::Right => NSTextAlignment::Right,
        TextAlign::Center => NSTextAlignment::Center,
        TextAlign::Justify => NSTextAlignment::Justified,
        TextAlign::Start => NSTextAlignment::Natural,
        // UIKit has no "end": right, as in left-to-right text.
        TextAlign::End => NSTextAlignment::Right,
    }
}

fn line_break_mode(layout: &TextLayout) -> NSLineBreakMode {
    match (layout.overflow, layout.soft_wrap) {
        (TextOverflow::Ellipsis, _) => NSLineBreakMode::ByTruncatingTail,
        (_, false) => NSLineBreakMode::ByClipping,
        _ => NSLineBreakMode::ByWordWrapping,
    }
}

/// Configures `label` (a `Text` or the sizing label) for `layout`.
fn apply_text(label: &UILabel, layout: &TextLayout) {
    label.setAttributedText(Some(&attributed(layout)));
    label.setTextAlignment(text_alignment(layout.align));
    label.setLineBreakMode(line_break_mode(layout));
    let max = layout.max_lines.map_or(0, |n| n as isize);
    let lines = if layout.soft_wrap {
        max
    } else {
        // No wrapping: one line per paragraph.
        let paragraphs = layout.text().split('\n').count() as isize;
        if max == 0 {
            paragraphs
        } else {
            max.min(paragraphs)
        }
    };
    label.setNumberOfLines(lines);
}

/// Sets the system font at `size`, scaled to the Dynamic Type text size.
fn set_font(label: &UILabel, size: f64) {
    let font = UIFont::systemFontOfSize(scaled(size));
    // SAFETY: `font` is a valid, retained UIFont and we are on the main
    // thread (`UILabel` is main-thread-only, so `label` proves it). The
    // binding is `unsafe` only because the property is null_resettable;
    // we always pass a non-null font.
    unsafe { label.setFont(Some(&font)) };
}

/// Logs an operation (debug builds) and counts it as one native call
/// (`nilk_core::stats`; strings add their bytes where they are passed).
fn op(args: std::fmt::Arguments<'_>) {
    nilk_core::stats::native_call(8);
    if cfg!(debug_assertions) {
        log::debug!("op: {args}");
    }
}

impl Backend for IosBackend<'_> {
    fn create_node(&mut self, id: NodeId, kind: NodeKind) {
        op(format_args!("create {id} {kind:?}"));
        let view = match kind {
            NodeKind::Text => NativeView::Label(new_label(self.mtm)),
            NodeKind::Button => {
                let button = UIButton::buttonWithType(UIButtonType::System, self.mtm);
                if let Some(title) = button.titleLabel() {
                    set_font(&title, FONT_SIZE);
                }
                NativeView::Button {
                    button,
                    target: None,
                }
            }
            NodeKind::Image => {
                let view = UIImageView::new(self.mtm);
                view.setClipsToBounds(true);
                NativeView::Image(ImageNode {
                    view,
                    src: None,
                    fit: 6,
                    natural: None,
                    tinted: false,
                })
            }
            NodeKind::TextField => {
                let field = UITextField::new(self.mtm);
                field.setBorderStyle(UITextBorderStyle::RoundedRect);
                field.setFont(Some(&UIFont::systemFontOfSize(scaled(FONT_SIZE))));
                let target = self.target(id);
                // SAFETY: `onEditingChanged:` is an action of `EventTarget`
                // taking the field; the control doesn't retain the target,
                // which `targets` keeps until the node is destroyed.
                unsafe {
                    field.addTarget_action_forControlEvents(
                        Some(&target),
                        sel!(onEditingChanged:),
                        UIControlEvents::EditingChanged,
                    )
                };
                field.setDelegate(Some(ProtocolObject::from_ref(&*target)));
                NativeView::Field(field, Box::default())
            }
            NodeKind::DatePicker => {
                let picker = UIDatePicker::new(self.mtm);
                picker.setPreferredDatePickerStyle(UIDatePickerStyle::Compact);
                let target = self.target(id);
                // SAFETY: `onDateChanged:` is an action of `EventTarget`
                // taking the picker; `targets` keeps the target alive.
                unsafe {
                    picker.addTarget_action_forControlEvents(
                        Some(&target),
                        sel!(onDateChanged:),
                        UIControlEvents::ValueChanged,
                    )
                };
                NativeView::DatePicker(picker)
            }
            NodeKind::ScrollView => {
                let scroll = UIScrollView::new(self.mtm);
                // SafeArea widgets handle insets, as on Android.
                scroll.setContentInsetAdjustmentBehavior(
                    UIScrollViewContentInsetAdjustmentBehavior::Never,
                );
                let content = UIView::new(self.mtm);
                scroll.addSubview(&content);
                let target = self.target(id);
                // SAFETY: the delegate is weak; `targets` keeps it alive
                // and it is cleared before the target is released.
                unsafe { scroll.setDelegate(Some(ProtocolObject::from_ref(&*target))) };
                NativeView::Scroll { scroll, content }
            }
            NodeKind::Navigator => {
                let view = UIView::new(self.mtm);
                let stack = navigation::NavStack::new(self.mtm, id, &view);
                NativeView::Navigator { view, stack }
            }
            NodeKind::Screen => {
                let view = UIView::new(self.mtm);
                let controller = navigation::ScreenController::new(self.mtm, &view);
                NativeView::Screen { view, controller }
            }
            NodeKind::Tabs => {
                let view = UIView::new(self.mtm);
                let tabs = navigation::TabsController::new(self.mtm, id, &view);
                NativeView::Tabs { view, tabs }
            }
            // View, and kinds this backend does not know yet.
            _ => NativeView::View(UIView::new(self.mtm)),
        };
        self.nodes.insert(id, view);
    }

    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
        match value {
            // A text field's text: it may be a password or a recovery phrase.
            PropValue::Str(s) if name == "value" => op(format_args!(
                "set_prop {node} {name}={}",
                nilk_core::debug::redact_text(s)
            )),
            _ => op(format_args!("set_prop {node} {name}={value:?}")),
        }
        nilk_core::stats::native_bytes(
            name.len()
                + match value {
                    PropValue::Str(s) => s.len(),
                    _ => 8,
                },
        );
        let str_of = |v: &PropValue| match v {
            PropValue::Str(s) => Some(s.clone()),
            _ => None,
        };
        let int_of = |v: &PropValue, default: i64| match v {
            PropValue::Int(i) => *i,
            _ => default,
        };
        let on = !matches!(value, PropValue::Bool(false));
        let on_true = matches!(value, PropValue::Bool(true));
        let float_of = |v: &PropValue| match v {
            PropValue::Float(f) => Some(*f as f32),
            _ => None,
        };
        let color_of = |v: &PropValue| match v {
            PropValue::Int(c) => Some(Color(*c as u32)),
            _ => None,
        };
        if name == "hidden" {
            // Hidden views keep their frame and get no touches.
            self.view(node)
                .setHidden(matches!(value, PropValue::Bool(true)));
            return;
        }
        if let Some(NativeView::DatePicker(picker)) = self.nodes.get(&node) {
            if !date_picker::set_prop(picker, name, value) {
                log::warn!("unsupported prop {name} on date picker {node}");
            }
            return;
        }
        match self.nodes.get_mut(&node) {
            Some(NativeView::Image(img)) => {
                match name {
                    "src" => {
                        let src = str_of(value);
                        if src != img.src {
                            img.view.setImage(None);
                            img.natural = None;
                            img.src = src.clone();
                            if let Some(src) = src {
                                widgets::load_image(node, src);
                            }
                        }
                    }
                    "fit" => {
                        img.fit = int_of(value, 6);
                        widgets::apply_fit(&img.view, img.fit, img.natural);
                    }
                    "tint" => {
                        let color = match value {
                            PropValue::Int(c) => Some(Color(*c as u32)),
                            _ => None,
                        };
                        img.tinted = color.is_some();
                        // SAFETY: `tintColor` is null-resettable: None
                        // restores the inherited tint.
                        unsafe { img.view.setTintColor(color.map(ui_color).as_deref()) };
                        // Redrawn as a template (or not) from now on.
                        let current = img.view.image();
                        widgets::show_image(&img.view, current.as_deref(), img.tinted);
                    }
                    _ => log::warn!("unsupported prop {name} on image {node}"),
                }
                return;
            }
            Some(NativeView::Field(field, style)) => {
                match name {
                    "value" => {
                        let v = str_of(value).unwrap_or_default();
                        let shown = field.text().map(|t| t.to_string()).unwrap_or_default();
                        // Setting the text reports no edit (no echo).
                        if shown != v {
                            field.setText(Some(&NSString::from_str(&v)));
                        }
                    }
                    "hint" => {
                        style.hint = str_of(value);
                        style.apply(field);
                    }
                    "hint_color" => {
                        style.hint_color = color_of(value);
                        style.apply(field);
                    }
                    "collapsed" => field.setBorderStyle(if on_true {
                        UITextBorderStyle::None
                    } else {
                        UITextBorderStyle::RoundedRect
                    }),
                    "font_family" | "font_size" | "font_weight" | "italic" | "color"
                    | "letter_spacing" => {
                        let s = &mut style.style;
                        match name {
                            "font_family" => s.font_family = str_of(value),
                            "font_size" => s.font_size = float_of(value),
                            "font_weight" => {
                                s.font_weight = match value {
                                    PropValue::Int(w) => Some(FontWeight(*w as u16)),
                                    _ => None,
                                }
                            }
                            "italic" => s.font_style = on_true.then_some(FontStyle::Italic),
                            "color" => s.color = color_of(value),
                            _ => s.letter_spacing = float_of(value),
                        }
                        style.apply(field);
                    }
                    "obscure" => field.setSecureTextEntry(matches!(value, PropValue::Bool(true))),
                    "keyboard" => {
                        let kind = int_of(value, 0);
                        field.setKeyboardType(match kind {
                            2 => UIKeyboardType::DecimalPad,
                            3 => UIKeyboardType::PhonePad,
                            4 => UIKeyboardType::EmailAddress,
                            5 => UIKeyboardType::URL,
                            6 => UIKeyboardType::ASCIICapable,
                            _ => UIKeyboardType::Default,
                        });
                        field.setAutocapitalizationType(if matches!(kind, 4..=6) {
                            UITextAutocapitalizationType::None
                        } else {
                            UITextAutocapitalizationType::Sentences
                        });
                    }
                    "action" => field.setReturnKeyType(match int_of(value, 0) {
                        1 => UIReturnKeyType::Go,
                        2 => UIReturnKeyType::Next,
                        3 => UIReturnKeyType::Search,
                        4 => UIReturnKeyType::Send,
                        5 => UIReturnKeyType::Default,
                        _ => UIReturnKeyType::Done,
                    }),
                    "enabled" => field.setEnabled(on),
                    // A UITextField has one line.
                    "max_lines" => {}
                    _ => log::warn!("unsupported prop {name} on field {node}"),
                }
                return;
            }
            Some(NativeView::Screen { controller, .. }) => {
                let on = matches!(value, PropValue::Bool(true));
                match name {
                    "title" => navigation::set_title(controller, str_of(value).as_deref(), false),
                    "tab_title" => {
                        navigation::set_title(controller, str_of(value).as_deref(), true)
                    }
                    "header" => controller.set_header(on),
                    "modal" => controller.set_modal(on),
                    // Its modal's controller already covers the window.
                    "presented" => {}
                    _ => log::warn!("unsupported prop {name} on screen {node}"),
                }
                return;
            }
            Some(NativeView::Tabs { tabs, .. }) => {
                if name == "selected" {
                    tabs.select(int_of(value, 0).max(0) as usize);
                }
                return;
            }
            Some(NativeView::Scroll { .. }) => {
                if name == "axis" {
                    let vertical = int_of(value, 1) != 0;
                    self.target(node).set_vertical(vertical);
                }
                return;
            }
            _ => {}
        }
        let NativeView::Button { button, .. } = self.node(node) else {
            log::warn!("unsupported prop {name} on {node}");
            return;
        };
        match (name, value) {
            ("label", PropValue::Str(s)) => {
                button.setTitle_forState(Some(&NSString::from_str(s)), UIControlState::Normal)
            }
            ("label", PropValue::Unset) => button.setTitle_forState(None, UIControlState::Normal),
            ("enabled", PropValue::Bool(_) | PropValue::Unset) => {
                button.setEnabled(!matches!(value, PropValue::Bool(false)))
            }
            _ => log::warn!("unsupported prop {name} on {node}"),
        }
    }

    fn set_text(&mut self, node: NodeId, text: &str) {
        op(format_args!("set_text {node} {text:?}"));
        nilk_core::stats::native_bytes(text.len());
        let text = NSString::from_str(text);
        match self.node(node) {
            NativeView::Label(label) => label.setText(Some(&text)),
            NativeView::Button { button, .. } => {
                button.setTitle_forState(Some(&text), UIControlState::Normal)
            }
            _ => log::warn!("set_text on a non-Text node {node}"),
        }
    }

    fn set_style_prop(&mut self, node: NodeId, prop: &StyleProp) {
        op(format_args!("style {node} {prop}"));
        let view = self.node(node).as_view();
        match prop {
            StyleProp::Background(c) => view.setBackgroundColor(Some(&ui_color(*c))),
            StyleProp::Opacity(o) => view.setAlpha(f64::from(*o) as _),
            StyleProp::Clip(radius) => {
                view.setClipsToBounds(radius.is_some());
                round_corners(&view.layer(), radius.unwrap_or_default());
            }
            StyleProp::Decoration(d) => {
                if let Some(Decor {
                    gradient: Some(g), ..
                }) = self.decorations.remove(&node)
                {
                    g.removeFromSuperlayer();
                }
                let view = self.node(node).as_view();
                if let Some(decor) = apply_decoration(view, d) {
                    layout_decoration(view, &decor);
                    self.decorations.insert(node, decor);
                }
            }
            StyleProp::Transform(t) => view.layer().setTransform(ca_transform(t)),
            // Drawing order; touches still follow the subview order.
            StyleProp::ZIndex(z) => view.layer().setZPosition(f64::from(*z) as _),
            StyleProp::ClipShape(_) | StyleProp::ShaderMask(_) => {
                let mask = match prop {
                    StyleProp::ClipShape(Some(s)) => Some(Mask::Shape(s.clone())),
                    StyleProp::ShaderMask(Some(g)) => Some(Mask::Gradient(g.clone())),
                    _ => None,
                };
                match mask {
                    Some(mask) => {
                        apply_mask(view, &mask);
                        self.masks.insert(node, mask);
                    }
                    None => {
                        // SAFETY: removing the mask; nothing else holds it.
                        unsafe { view.layer().setMask(None) };
                        self.masks.remove(&node);
                    }
                }
            }
            StyleProp::ColorFilter(f) => {
                if f.is_some() {
                    log::debug!("ColorFiltered is not drawn on iOS yet");
                }
            }
            _ => log::warn!("unsupported style {prop} on {node}"),
        }
    }

    fn set_frame(&mut self, node: NodeId, frame: Rect) {
        op(format_args!("frame {node} {frame}"));
        let view = self.node(node).as_view();
        place(view, frame);
        // Navigators and tabs join the controller hierarchy once in place.
        match self.node(node) {
            NativeView::Navigator { view, stack } => navigation::adopt(&stack.nav, view, self.root),
            NativeView::Tabs { view, tabs } => navigation::adopt(tabs, view, self.root),
            _ => {}
        }
        if let Some(decor) = self.decorations.get(&node) {
            layout_decoration(view, decor);
        }
        if let Some(mask) = self.masks.get(&node) {
            apply_mask(view, mask);
        }
        if let NativeView::Image(img) = self.node(node) {
            widgets::apply_fit(&img.view, img.fit, img.natural);
        }
    }

    fn measure_text(&mut self, text: &TextLayout, max_width: Option<f32>) -> Size {
        nilk_core::stats::native_call(8 + text.text().len());
        apply_text(self.sizing_label, text);
        fit(self.sizing_label, max_width)
    }

    fn set_text_layout(&mut self, node: NodeId, layout: &TextLayout) {
        op(format_args!("set_text_layout {node} {layout}"));
        match self.node(node) {
            NativeView::Label(label) => apply_text(label, layout),
            _ => log::warn!("set_text_layout on a non-Text node {node}"),
        }
    }

    fn measure_node(&mut self, node: NodeId, max_width: Option<f32>) -> Size {
        nilk_core::stats::native_call(16);
        fit(self.node(node).as_view(), max_width)
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        op(format_args!("insert {parent} <- {child} @{index}"));
        match (self.node(parent), self.node(child)) {
            // `set_stack` shows a navigator's screens.
            (NativeView::Navigator { .. }, _) => return,
            (NativeView::Tabs { tabs, .. }, NativeView::Screen { controller, .. }) => {
                tabs.insert(controller, index);
                return;
            }
            _ => {}
        }
        // A scroll view's children go in its content view.
        let parent = self.view(parent);
        let child = self.node(child).as_view();
        // A move: take the view out first so `index` means its final
        // position, as the Backend contract says.
        if child
            .superview()
            .is_some_and(|s| std::ptr::eq(&*s, &*parent))
        {
            child.removeFromSuperview();
        }
        parent.insertSubview_atIndex(child, index as isize);
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        op(format_args!("remove {parent} -/- {child}"));
        match (self.node(parent), self.node(child)) {
            // A popped screen leaves with the next `set_stack`, animated.
            (NativeView::Navigator { .. }, _) => return,
            (NativeView::Tabs { tabs, .. }, NativeView::Screen { controller, .. }) => {
                tabs.remove(controller);
                return;
            }
            _ => {}
        }
        self.node(child).as_view().removeFromSuperview();
    }

    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
        op(format_args!("listen {node} {event:?} {enabled}"));
        if matches!(event, EventKind::TabSelect | EventKind::NavigatorPop) {
            // Tab bar and navigation controllers always report.
            return;
        }
        if event != EventKind::Press {
            let Some(bit) = event_bit(event) else {
                log::warn!("unsupported event {event:?} on {node}");
                return;
            };
            self.target(node).set(bit, enabled);
            if let NativeView::View(view) = self.node(node) {
                let view = view.clone();
                self.update_gestures(node, &view);
            }
            return;
        }
        let mtm = self.mtm;
        let Some(NativeView::Button { button, target }) = self.nodes.get_mut(&node) else {
            log::warn!("press handlers are only supported on buttons ({node})");
            return;
        };
        if let Some(old) = target.take() {
            // SAFETY: `old` is alive (we hold it); `None` removes all its
            // actions, so the button no longer messages it once released.
            unsafe {
                button.removeTarget_action_forControlEvents(
                    Some(&old),
                    None,
                    UIControlEvents::AllEvents,
                )
            };
        }
        if enabled {
            let new = PressTarget::new(mtm, node);
            // SAFETY: `onTap:` is implemented by `PressTarget` with the action
            // signature UIKit expects. UIControl does not retain the target;
            // it is kept alive in `target` and detached before release.
            unsafe {
                button.addTarget_action_forControlEvents(
                    Some(&new),
                    sel!(onTap:),
                    UIControlEvents::TouchUpInside,
                )
            };
            *target = Some(new);
        }
    }

    fn destroy_node(&mut self, node: NodeId) {
        op(format_args!("destroy {node}"));
        self.decorations.remove(&node);
        self.masks.remove(&node);
        match self.node(node) {
            NativeView::Navigator { stack, .. } => stack.tear_down(),
            NativeView::Tabs { tabs, .. } => navigation::orphan(tabs),
            _ => {}
        }
        if let Some(t) = self.targets.remove(&node) {
            // Detach everything that refers to the target before releasing
            // it (none of them retain it).
            let view = self.node(node).as_view();
            for r in &t.recognizers {
                view.removeGestureRecognizer(r);
            }
            match self.node(node) {
                NativeView::Field(field, _) => {
                    field.setDelegate(None);
                    // SAFETY: `None` removes all of the target's actions.
                    unsafe {
                        field.removeTarget_action_forControlEvents(
                            Some(&t.target),
                            None,
                            UIControlEvents::AllEvents,
                        )
                    };
                }
                // SAFETY: clearing the delegate has no preconditions.
                NativeView::Scroll { scroll, .. } => unsafe { scroll.setDelegate(None) },
                _ => {}
            }
        }
        if let Some(NativeView::Button {
            button,
            target: Some(target),
        }) = self.nodes.remove(&node)
        {
            // SAFETY: as in `set_event_handler`: detach before releasing.
            unsafe {
                button.removeTarget_action_forControlEvents(
                    Some(&target),
                    None,
                    UIControlEvents::AllEvents,
                )
            };
        }
    }

    fn set_content_size(&mut self, node: NodeId, size: Size) {
        op(format_args!(
            "content_size {node} {}x{}",
            size.width, size.height
        ));
        let NativeView::Scroll { scroll, content } = self.node(node) else {
            log::warn!("content size on a non-scroll node {node}");
            return;
        };
        let cg = CGSize::new(size.width.into(), size.height.into());
        content.setFrame(CGRect::new(CGPoint::new(0.0, 0.0), cg));
        scroll.setContentSize(cg);
        // The largest offset changed: report it.
        if let Some(t) = self.targets.get(&node) {
            t.target.report_scroll(scroll);
        }
    }

    fn scroll_to(&mut self, node: NodeId, offset: f32, animated: bool) {
        op(format_args!(
            "scroll_to {node} {offset} animated={animated}"
        ));
        let NativeView::Scroll { scroll, .. } = self.node(node) else {
            return;
        };
        let vertical = self.targets.get(&node).is_none_or(|t| t.target.vertical());
        let (content, bounds) = (scroll.contentSize(), scroll.bounds().size);
        let o = f64::from(offset);
        let point = if vertical {
            CGPoint::new(0.0, o.clamp(0.0, (content.height - bounds.height).max(0.0)))
        } else {
            CGPoint::new(o.clamp(0.0, (content.width - bounds.width).max(0.0)), 0.0)
        };
        // Reports through scrollViewDidScroll:.
        scroll.setContentOffset_animated(point, animated);
    }

    fn mount_root(&mut self, node: NodeId) {
        op(format_args!("mount_root {node}"));
        // The root fills the controller's view; SafeArea widgets inset
        // their content (the safe area is reported with the window size).
        let root = self.view(node);
        root.setFrame(self.container.bounds());
        root.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        self.container.addSubview(&root);
    }

    fn set_stack(&mut self, navigator: NodeId, screens: &[NodeId], transition: Transition) {
        op(format_args!("stack {navigator} {screens:?} {transition:?}"));
        let controllers: Vec<Retained<navigation::ScreenController>> = screens
            .iter()
            .filter_map(|s| match self.node(*s) {
                NativeView::Screen { controller, .. } => Some(controller.clone()),
                _ => None,
            })
            .collect();
        let NativeView::Navigator { view, stack } = self.node(navigator) else {
            log::error!("stack of {navigator}, which is not a navigator");
            return;
        };
        navigation::adopt(&stack.nav, view, self.root);
        stack.set_stack(self.mtm, &controllers, transition);
    }

    fn screen_insets(&mut self, screen: NodeId) -> EdgeInsets {
        match self.node(screen) {
            NativeView::Screen { controller, .. } => controller.insets(),
            _ => EdgeInsets::ZERO,
        }
    }

    fn set_back_target(&mut self, navigator: Option<NodeId>) {
        op(format_args!("back_target {navigator:?}"));
        navigation::set_back_target(navigator);
    }

    fn request_flush(&mut self) {
        op(format_args!("request_flush"));
        DispatchQueue::main().exec_async(flush);
    }

    fn waker(&self) -> Option<std::sync::Arc<dyn Fn() + Send + Sync>> {
        // GCD's main queue accepts work from any thread.
        Some(std::sync::Arc::new(|| {
            DispatchQueue::main().exec_async(flush)
        }))
    }
}
