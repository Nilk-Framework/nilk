//! iOS backend for Nilk.
//!
//! # FFI surface
//! [`export_app!`] generates two C functions in the app's `staticlib`
//! (declared in `platforms/ios/include/nilk.h`):
//!
//! | Swift (`SceneDelegate`)                         | Rust      |
//! |-------------------------------------------------|-----------|
//! | `scene(_:willConnectTo:)` → `nilk_start(scene)` | [`start`] |
//! | `sceneDidDisconnect(_:)` → `nilk_stop()`        | [`stop`]  |
//!
//! Taps don't pass through Swift: Rust defines an Objective-C class
//! (`NilkPressTarget`) and registers it with
//! `addTarget:action:forControlEvents:`. `Backend::request_flush` posts
//! [`flush`] to the main dispatch queue with GCD (`dispatch2`).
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

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use dispatch2::DispatchQueue;
use nilk_core::{
    Backend, Event, EventKind, NodeId, NodeKind, PressEvent, PropValue, VirtualDom, Widget,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::NSString;
use objc2_ui_kit::{
    NSTextAlignment, UIButton, UIButtonType, UIColor, UIControlEvents, UIControlState, UIFont,
    UILabel, UILayoutConstraintAxis, UIStackView, UIStackViewAlignment, UIView, UIViewController,
    UIWindow, UIWindowScene,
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
    };
}

const LOG_SUBSYSTEM: &str = "dev.nilk";
const MARGIN: f64 = 20.0;
const SPACING: f64 = 12.0;
const FONT_SIZE: f64 = 20.0;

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
    Stack(Retained<UIStackView>),
    Label(Retained<UILabel>),
    Button {
        button: Retained<UIButton>,
        /// Kept alive here because UIControl does not retain its targets.
        target: Option<Retained<PressTarget>>,
    },
}

impl NativeView {
    fn as_view(&self) -> &UIView {
        match self {
            NativeView::Stack(v) => v,
            NativeView::Label(v) => v,
            NativeView::Button { button, .. } => button,
        }
    }
}

struct State {
    /// Keeps the window (and the view hierarchy) alive.
    window: Retained<UIWindow>,
    /// The root view controller's view; the root stack is pinned inside it.
    container: Retained<UIView>,
    nodes: HashMap<NodeId, NativeView>,
    dom: VirtualDom,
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
            container,
            nodes,
            dom,
            ..
        }) = guard.as_mut()
        else {
            log::warn!("{what} after nilk_stop; ignoring");
            return;
        };
        let mut backend = IosBackend {
            mtm,
            container,
            nodes,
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
        let controller = UIViewController::new(mtm);
        let container = controller.view().expect("view controller has no view");
        container.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        window.setRootViewController(Some(&controller));

        STATE.with_borrow_mut(|s| {
            *s = Some(State {
                window: window.clone(),
                container,
                nodes: HashMap::new(),
                dom: VirtualDom::new(root),
            })
        });
        with_state("nilk_start", |dom, b| dom.rebuild(b));
        window.makeKeyAndVisible();
    });
}

/// Runs a flush requested by `Backend::request_flush`.
fn flush() {
    nilk_core::ffi_guard("flush", (), || with_state("flush", |dom, b| dom.flush(b)));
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
    container: &'a UIView,
    nodes: &'a mut HashMap<NodeId, NativeView>,
}

impl IosBackend<'_> {
    fn node(&self, id: NodeId) -> &NativeView {
        self.nodes
            .get(&id)
            .unwrap_or_else(|| panic!("unknown node {id}"))
    }

    fn stack(&self, id: NodeId) -> Retained<UIStackView> {
        match self.node(id) {
            NativeView::Stack(s) => s.clone(),
            _ => panic!("{id} is not a View"),
        }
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

fn op(args: std::fmt::Arguments<'_>) {
    if cfg!(debug_assertions) {
        log::debug!("op: {args}");
    }
}

impl Backend for IosBackend<'_> {
    fn create_node(&mut self, id: NodeId, kind: NodeKind) {
        op(format_args!("create {id} {kind:?}"));
        let view = match kind {
            NodeKind::Column => {
                let stack = UIStackView::new(self.mtm);
                stack.setAxis(UILayoutConstraintAxis::Vertical);
                stack.setSpacing(SPACING);
                stack.setAlignment(UIStackViewAlignment::Fill);
                NativeView::Stack(stack)
            }
            NodeKind::Text => {
                let label = UILabel::new(self.mtm);
                label.setTextAlignment(NSTextAlignment::Center);
                label.setNumberOfLines(0);
                set_font(&label, FONT_SIZE);
                NativeView::Label(label)
            }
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
        };
        self.nodes.insert(id, view);
    }

    fn set_prop(&mut self, node: NodeId, name: &str, value: &PropValue) {
        op(format_args!("set_prop {node} {name}={value:?}"));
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
            _ => log::warn!("unsupported prop {name}={value:?} on {node}"),
        }
    }

    fn set_text(&mut self, node: NodeId, text: &str) {
        op(format_args!("set_text {node} {text:?}"));
        let text = NSString::from_str(text);
        match self.node(node) {
            NativeView::Label(label) => label.setText(Some(&text)),
            NativeView::Button { button, .. } => {
                button.setTitle_forState(Some(&text), UIControlState::Normal)
            }
            NativeView::Stack(_) => log::warn!("set_text on View {node}"),
        }
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId, index: usize) {
        op(format_args!("insert {parent} <- {child} @{index}"));
        let stack = self.stack(parent);
        let child = self.node(child).as_view();
        // A move: take the view out first so `index` means its final
        // position, as the Backend contract says.
        if child
            .superview()
            .is_some_and(|s| std::ptr::eq(&*s, &**stack as &UIView))
        {
            stack.removeArrangedSubview(child);
            child.removeFromSuperview();
        }
        stack.insertArrangedSubview_atIndex(child, index);
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        op(format_args!("remove {parent} -/- {child}"));
        let stack = self.stack(parent);
        let child = self.node(child).as_view();
        // removeArrangedSubview keeps it as a subview; also detach it.
        stack.removeArrangedSubview(child);
        child.removeFromSuperview();
    }

    fn set_event_handler(&mut self, node: NodeId, event: EventKind, enabled: bool) {
        op(format_args!("listen {node} {event:?} {enabled}"));
        let EventKind::Press = event;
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

    fn mount_root(&mut self, node: NodeId) {
        op(format_args!("mount_root {node}"));
        let root = self.stack(node);
        root.setTranslatesAutoresizingMaskIntoConstraints(false);
        self.container.addSubview(&root);
        let guide = self.container.safeAreaLayoutGuide();
        for constraint in [
            root.topAnchor()
                .constraintEqualToAnchor_constant(&guide.topAnchor(), MARGIN),
            root.leadingAnchor()
                .constraintEqualToAnchor_constant(&guide.leadingAnchor(), MARGIN),
            guide
                .trailingAnchor()
                .constraintEqualToAnchor_constant(&root.trailingAnchor(), MARGIN),
        ] {
            constraint.setActive(true);
        }
    }

    fn request_flush(&mut self) {
        op(format_args!("request_flush"));
        DispatchQueue::main().exec_async(flush);
    }
}
