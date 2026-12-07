//! iOS backend for Nilk.
//!
//! # FFI surface
//! [`export_app!`] generates two C-ABI functions in the app's `staticlib`
//! (declared in `platforms/ios/include/nilk.h`):
//!
//! | Swift (`SceneDelegate`)                       | Rust      |
//! |-----------------------------------------------|-----------|
//! | `scene(_:willConnectTo:)` → `nilk_start(scene)` | [`start`] |
//! | `sceneDidDisconnect(_:)` → `nilk_stop()`        | [`stop`]  |
//!
//! Taps never pass through Swift: Rust defines an Objective-C class
//! (`NilkTapTarget`) and registers it with
//! `addTarget:action:forControlEvents:`.
//!
//! # Main thread
//! - UIKit calls the scene delegate and control actions on the main thread.
//! - Every entry point obtains a [`MainThreadMarker`], which panics (and is
//!   caught and logged by `ffi_guard`) if it is called from another thread.
//! - `objc2-ui-kit` requires that marker to create any view, so creating a
//!   UIKit view off the main thread does not compile.
//! - All state lives in a `thread_local!`.
//!
//! # Handles
//! Every UIKit object we create is held as a `Retained<_>` (a +1 retain)
//! in a table keyed by [`ViewId`]. `UIControl` does not retain its targets,
//! so the table also owns every `NilkTapTarget`, and detaches them from
//! their buttons before releasing them. [`stop`] drops everything.
#![cfg(target_os = "ios")]

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use nilk_core::{AppFn, Backend, Runtime, ViewId};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    NSTextAlignment, UIButton, UIButtonType, UIColor, UIControlEvents, UIControlState, UIFont,
    UILabel, UIView, UIViewAutoresizing, UIViewController, UIWindow, UIWindowScene,
};

#[doc(hidden)]
pub use nilk_core;

/// Generates the C entry points for an app. Use it once, in the crate that
/// builds the `staticlib`:
///
/// ```ignore
/// nilk_ios::export_app!(nilk_core::demo::hello);
/// ```
#[macro_export]
macro_rules! export_app {
    ($app:path) => {
        /// Called from `SceneDelegate.scene(_:willConnectTo:options:)` with
        /// an unretained pointer to the `UIWindowScene`.
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub extern "C" fn nilk_start(scene: *mut ::core::ffi::c_void) {
            $crate::start(scene, $app);
        }

        /// Called from `SceneDelegate.sceneDidDisconnect(_:)`.
        // SAFETY: (no_mangle) unique C symbol, declared in nilk.h with a
        // matching signature.
        #[unsafe(no_mangle)]
        pub extern "C" fn nilk_stop() {
            $crate::stop();
        }
    };
}

const LOG_SUBSYSTEM: &str = "dev.nilk";

// Phase 1 "layout": a hard-coded vertical stack.
const MARGIN: f64 = 20.0;
const TOP: f64 = 160.0;
const ROW_HEIGHT: f64 = 48.0;
const SPACING: f64 = 12.0;

define_class!(
    /// Target object for `UIButton` touch-up-inside events. Carries the
    /// `ViewId` of the button and forwards taps to the Rust runtime.
    // SAFETY:
    // - NSObject has no subclassing requirements.
    // - `NilkTapTarget` does not implement `Drop`.
    // - The class is main-thread-only, matching how UIKit sends actions.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NilkTapTarget"]
    #[ivars = ViewId]
    struct TapTarget;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for TapTarget {}

    impl TapTarget {
        // SAFETY: the selector `onTap:` takes one object argument and returns
        // void, matching this signature.
        #[unsafe(method(onTap:))]
        fn on_tap(&self, _sender: Option<&AnyObject>) {
            let view = *self.ivars();
            nilk_core::ffi_guard("NilkTapTarget.onTap:", (), || dispatch_tap(view));
        }
    }
);

impl TapTarget {
    fn new(mtm: MainThreadMarker, view: ViewId) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(view);
        // SAFETY: `init` is NSObject's designated initialiser, and the ivars
        // have just been set.
        unsafe { msg_send![super(this), init] }
    }
}

/// A view we own, typed so `set_text` knows which setter to call.
enum NativeView {
    Container(Retained<UIView>),
    Label(Retained<UILabel>),
    Button(Retained<UIButton>),
}

impl NativeView {
    fn as_view(&self) -> &UIView {
        match self {
            NativeView::Container(v) => v,
            NativeView::Label(v) => v,
            NativeView::Button(v) => v,
        }
    }
}

/// Every native object Rust owns, keyed by `ViewId`.
struct ViewTable {
    views: HashMap<ViewId, NativeView>,
    /// `(button, target)` pairs: UIControl keeps an *unretained* pointer to
    /// its target, so we must keep the target alive as long as the button
    /// can fire.
    targets: Vec<(Retained<UIButton>, Retained<TapTarget>)>,
    next_id: u64,
    /// Next free y position in the root's vertical stack.
    next_y: f64,
}

impl Drop for ViewTable {
    fn drop(&mut self) {
        for (button, target) in &self.targets {
            // SAFETY: `target` is a live object; `None` for the action removes
            // all of its actions, so the button can no longer message it after
            // we release it below.
            unsafe {
                button.removeTarget_action_forControlEvents(
                    Some(target),
                    None,
                    UIControlEvents::AllEvents,
                );
            }
        }
    }
}

struct State {
    /// Keeps the window (and with it the whole view hierarchy) alive.
    window: Retained<UIWindow>,
    /// Dropped after `window` (field order); its `Drop` detaches tap
    /// targets before they are released.
    views: ViewTable,
    runtime: Runtime,
    root: ViewId,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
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

/// Implementation of `nilk_start(scene)`.
#[doc(hidden)]
pub fn start(scene: *mut c_void, app: AppFn) {
    init_logging();
    nilk_core::ffi_guard("nilk_start", (), || {
        let mtm = MainThreadMarker::new().expect("nilk_start called off the main thread");
        log::info!("nilk_start: Rust is taking over the scene");

        // SAFETY: Swift passes `Unmanaged.passUnretained(windowScene)
        // .toOpaque()`, a valid pointer to a live UIWindowScene for the
        // duration of this call. `retain` takes our own +1 reference.
        let scene = unsafe { Retained::retain(scene.cast::<UIWindowScene>()) }
            .expect("nilk_start: scene pointer is null");

        // A reconnecting scene replaces any previous state.
        STATE.with_borrow_mut(|s| *s = None);

        let window = UIWindow::initWithWindowScene(UIWindow::alloc(mtm), &scene);
        let controller = UIViewController::new(mtm);
        let root_view = controller.view().expect("view controller has no view");
        root_view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        window.setRootViewController(Some(&controller));

        let mut views = ViewTable {
            views: HashMap::new(),
            targets: Vec::new(),
            next_id: 0,
            next_y: TOP,
        };
        let root = views.insert(NativeView::Container(root_view));

        let mut runtime = Runtime::new();
        let mut backend = IosBackend {
            mtm,
            views: &mut views,
            root,
            width: window.bounds().size.width,
        };
        runtime.start(&mut backend, app);

        window.makeKeyAndVisible();
        STATE.with_borrow_mut(|s| {
            *s = Some(State {
                window,
                views,
                runtime,
                root,
            })
        });
    });
}

/// Implementation of `nilk_stop()`.
#[doc(hidden)]
pub fn stop() {
    nilk_core::ffi_guard("nilk_stop", (), || {
        let _mtm = MainThreadMarker::new().expect("nilk_stop called off the main thread");
        if let Some(state) = STATE.with_borrow_mut(Option::take) {
            log::info!("nilk_stop: releasing {} views", state.views.views.len());
            state.window.setHidden(true);
            // Dropping `State` detaches tap targets, then releases every
            // Retained (window, views, targets).
            drop(state);
        }
    });
}

fn dispatch_tap(view: ViewId) {
    let mtm = MainThreadMarker::new().expect("tap delivered off the main thread");
    STATE.with(|cell| {
        // Taps arrive from the run loop, never while we already hold the
        // state; try_borrow_mut turns a violation into a logged panic.
        let mut guard = cell
            .try_borrow_mut()
            .expect("re-entrant call into nilk state");
        let Some(state) = guard.as_mut() else {
            log::warn!("tap on {view:?} after nilk_stop; ignoring");
            return;
        };
        let mut backend = IosBackend {
            mtm,
            width: state.window.bounds().size.width,
            views: &mut state.views,
            root: state.root,
        };
        state.runtime.dispatch_tap(&mut backend, view);
    });
}

impl ViewTable {
    fn insert(&mut self, view: NativeView) -> ViewId {
        self.next_id += 1;
        let id = ViewId(self.next_id);
        self.views.insert(id, view);
        id
    }

    fn get(&self, id: ViewId) -> &NativeView {
        self.views
            .get(&id)
            .unwrap_or_else(|| panic!("unknown view {id:?}"))
    }
}

fn set_font(label: &UILabel, size: f64) {
    let font = UIFont::systemFontOfSize(size);
    // SAFETY: `font` is a valid, retained UIFont and we are on the main
    // thread (`UILabel` is main-thread-only, so `label` proves it). The
    // binding is `unsafe` only because the property is null_resettable;
    // we always pass a non-null font.
    unsafe { label.setFont(Some(&font)) };
}

/// [`Backend`] over UIKit. Holding a `MainThreadMarker` makes it `!Send`.
struct IosBackend<'a> {
    mtm: MainThreadMarker,
    views: &'a mut ViewTable,
    root: ViewId,
    width: f64,
}

impl Backend for IosBackend<'_> {
    fn root(&self) -> ViewId {
        self.root
    }

    fn create_label(&mut self, text: &str) -> ViewId {
        let label = UILabel::new(self.mtm);
        label.setText(Some(&NSString::from_str(text)));
        label.setTextAlignment(NSTextAlignment::Center);
        set_font(&label, 24.0);
        self.views.insert(NativeView::Label(label))
    }

    fn create_button(&mut self, title: &str) -> ViewId {
        let button = UIButton::buttonWithType(UIButtonType::System, self.mtm);
        button.setTitle_forState(Some(&NSString::from_str(title)), UIControlState::Normal);
        if let Some(title_label) = button.titleLabel() {
            set_font(&title_label, 24.0);
        }
        self.views.insert(NativeView::Button(button))
    }

    fn set_text(&mut self, view: ViewId, text: &str) {
        let text = NSString::from_str(text);
        match self.views.get(view) {
            NativeView::Label(label) => label.setText(Some(&text)),
            NativeView::Button(button) => {
                button.setTitle_forState(Some(&text), UIControlState::Normal)
            }
            NativeView::Container(_) => panic!("set_text on container {view:?}"),
        }
    }

    fn add_child(&mut self, parent: ViewId, child: ViewId) {
        assert_eq!(
            parent, self.root,
            "Phase 1 only supports children of the root"
        );
        let y = self.views.next_y;
        self.views.next_y += ROW_HEIGHT + SPACING;
        let child = self.views.get(child).as_view();
        child.setFrame(CGRect::new(
            CGPoint::new(MARGIN, y),
            CGSize::new(self.width - 2.0 * MARGIN, ROW_HEIGHT),
        ));
        child.setAutoresizingMask(UIViewAutoresizing::FlexibleWidth);
        self.views.get(parent).as_view().addSubview(child);
    }

    fn on_tap(&mut self, view: ViewId) {
        let NativeView::Button(button) = self.views.get(view) else {
            panic!("Phase 1 only supports on_tap for buttons, got {view:?}");
        };
        let button = button.clone();
        let target = TapTarget::new(self.mtm, view);
        // SAFETY: `onTap:` is implemented by `TapTarget` with the action
        // signature UIKit expects. UIControl does not retain the target; we
        // keep it alive in `ViewTable::targets` and detach it in `Drop`.
        unsafe {
            button.addTarget_action_forControlEvents(
                Some(&target),
                sel!(onTap:),
                UIControlEvents::TouchUpInside,
            );
        }
        self.views.targets.push((button, target));
    }
}
