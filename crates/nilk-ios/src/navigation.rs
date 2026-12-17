//! Navigation's native containers: a `UINavigationController` per
//! `Navigator` (and one more, presented full screen, per modal), a
//! `UIViewController` per `Screen`, a `UITabBarController` per `Tabs`.
//!
//! Rust keeps laying out each screen's content: a screen's controller owns
//! a plain view that UIKit sizes, and the screen's Rust view sits in it at
//! the frame Rust gives it (the navigator's size).
//!
//! # Back
//! UIKit pops by itself (the back button, the edge swipe) only when the
//! core says this navigator is what back would pop (`set_back_target`):
//! then the pop is reported as `Event::NavigatorPopped`. Otherwise an
//! app's back handler comes first: the pop is cancelled and back goes to
//! the core, which may pop in turn.

use std::cell::{Cell, RefCell};

use dispatch2::DispatchQueue;
use nilk_core::{EdgeInsets, Event, NodeId};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::{
    UIBarButtonItem, UIBarButtonSystemItem, UIBarPositioningDelegate, UIColor, UIGestureRecognizer,
    UIGestureRecognizerDelegate, UIModalPresentationStyle, UINavigationBar,
    UINavigationBarDelegate, UINavigationController, UINavigationControllerDelegate,
    UINavigationItem, UITabBarController, UITabBarControllerDelegate, UIView, UIViewAutoresizing,
    UIViewController,
};

use crate::widgets::send;

/// A header's height below the status bar (an iPhone's navigation bar).
pub(crate) const HEADER_HEIGHT: f32 = 44.0;
/// A tab bar's height above the home indicator.
pub(crate) const TAB_BAR_HEIGHT: f32 = 49.0;

thread_local! {
    /// The navigator back would pop, as the core last said.
    static BACK_TARGET: Cell<Option<NodeId>> = const { Cell::new(None) };
    /// The window's safe area, for headers and tab bars.
    static SAFE_AREA: Cell<EdgeInsets> = const { Cell::new(EdgeInsets::ZERO) };
}

pub(crate) fn set_back_target(target: Option<NodeId>) {
    BACK_TARGET.set(target);
}

pub(crate) fn set_safe_area(insets: EdgeInsets) {
    SAFE_AREA.set(insets);
}

/// Back, as a press of Android's back button: the app's handlers, then the
/// navigators. After the current UIKit callback.
fn go_back() {
    DispatchQueue::main().exec_async(|| {
        nilk_core::ffi_guard("back", (), || {
            crate::with_state("back", |dom, b| {
                dom.back(b);
                dom.flush(b);
            });
        });
    });
}

pub(crate) struct ScreenIvars {
    header: Cell<bool>,
    modal: Cell<bool>,
    in_tabs: Cell<bool>,
}

define_class!(
    /// A screen's controller. Shows or hides its navigation controller's
    /// bar as it appears, as its `header` says.
    // SAFETY:
    // - UIViewController can be subclassed; `viewWillAppear:` calls super
    //   first.
    // - `NilkScreenController` does not implement `Drop`.
    // - Main-thread-only, like UIViewController.
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "NilkScreenController"]
    #[ivars = ScreenIvars]
    pub(crate) struct ScreenController;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for ScreenController {}

    impl ScreenController {
        // SAFETY: `viewWillAppear:` takes a BOOL and returns void.
        #[unsafe(method(viewWillAppear:))]
        fn view_will_appear(&self, animated: bool) {
            // SAFETY: UIKit requires overrides to call the superclass.
            let () = unsafe { msg_send![super(self), viewWillAppear: animated] };
            if let Some(nav) = self.navigationController() {
                nav.setNavigationBarHidden_animated(!self.ivars().header.get(), animated);
            }
        }
    }
);

impl ScreenController {
    /// A controller whose view holds `content` (the screen's Rust view).
    pub(crate) fn new(mtm: MainThreadMarker, content: &UIView) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ScreenIvars {
            header: Cell::new(false),
            modal: Cell::new(false),
            in_tabs: Cell::new(false),
        });
        // SAFETY: `init` is a valid initialiser of UIViewController.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let view = UIView::new(mtm);
        // Opaque, so the screen below doesn't show through as it moves.
        view.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
        view.addSubview(content);
        this.setView(Some(&view));
        this
    }

    pub(crate) fn set_header(&self, header: bool) {
        self.ivars().header.set(header);
        if let Some(nav) = self.navigationController()
            && nav
                .topViewController()
                .is_some_and(|top| std::ptr::eq(&*top, self.as_super()))
        {
            nav.setNavigationBarHidden_animated(!header, true);
        }
    }

    pub(crate) fn set_modal(&self, modal: bool) {
        self.ivars().modal.set(modal);
    }

    pub(crate) fn modal(&self) -> bool {
        self.ivars().modal.get()
    }

    pub(crate) fn set_in_tabs(&self, in_tabs: bool) {
        self.ivars().in_tabs.set(in_tabs);
    }

    /// Where the content keeps clear of the header and the tab bar, which
    /// extend into the window's unsafe area.
    pub(crate) fn insets(&self) -> EdgeInsets {
        let safe = SAFE_AREA.get();
        let top = if self.ivars().header.get() {
            safe.top + HEADER_HEIGHT
        } else {
            0.0
        };
        let bottom = if self.ivars().in_tabs.get() {
            safe.bottom + TAB_BAR_HEIGHT
        } else {
            0.0
        };
        EdgeInsets::only(0.0, top, 0.0, bottom)
    }
}

pub(crate) struct NavIvars {
    /// The navigator's node.
    node: NodeId,
    /// The index in the navigator's stack of this controller's first
    /// screen (0, or where a modal starts).
    start: Cell<usize>,
    /// How many screens it shows, as Rust last set: fewer means the user
    /// popped.
    count: Cell<usize>,
}

define_class!(
    /// A navigator's navigation controller (or one of its modals'). Its
    /// own delegate, and its pop gesture's.
    // SAFETY:
    // - UINavigationController can be subclassed; the overrides call
    //   super when they let UIKit pop.
    // - `NilkNavigationController` does not implement `Drop`.
    // - Main-thread-only, like UIViewController.
    #[unsafe(super(UINavigationController))]
    #[thread_kind = MainThreadOnly]
    #[name = "NilkNavigationController"]
    #[ivars = NavIvars]
    pub(crate) struct NavController;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for NavController {}

    impl NavController {
        // SAFETY: `popViewControllerAnimated:` takes a BOOL and returns a
        // controller or nil (autoreleased, method family none).
        #[unsafe(method_id(popViewControllerAnimated:))]
        fn pop_view_controller_animated(
            &self,
            animated: bool,
        ) -> Option<Retained<UIViewController>> {
            if self.may_pop() {
                // SAFETY: the same method of the superclass.
                unsafe { msg_send![super(self), popViewControllerAnimated: animated] }
            } else {
                go_back();
                None
            }
        }

        // SAFETY: the bar's close button action: one object argument.
        #[unsafe(method(nilkClose:))]
        fn close(&self, _sender: Option<&AnyObject>) {
            go_back();
        }
    }

    // SAFETY: no methods; UINavigationBarDelegate requires it.
    unsafe impl UIBarPositioningDelegate for NavController {}

    // SAFETY: the method matches the protocol's signature.
    unsafe impl UINavigationBarDelegate for NavController {
        #[unsafe(method(navigationBar:shouldPopItem:))]
        fn navigation_bar_should_pop_item(
            &self,
            bar: &UINavigationBar,
            item: &UINavigationItem,
        ) -> bool {
            if self.may_pop() {
                // SAFETY: UINavigationController implements this delegate
                // method; the arguments are passed on.
                unsafe { msg_send![super(self), navigationBar: bar, shouldPopItem: item] }
            } else {
                go_back();
                false
            }
        }
    }

    // SAFETY: the method matches the protocol's signature.
    unsafe impl UINavigationControllerDelegate for NavController {
        #[unsafe(method(navigationController:didShowViewController:animated:))]
        fn did_show(
            &self,
            nav: &UINavigationController,
            _controller: &UIViewController,
            _animated: bool,
        ) {
            let count = nav.viewControllers().count();
            let ivars = self.ivars();
            if count < ivars.count.get() {
                // The user popped (back button or swipe).
                ivars.count.set(count);
                send(
                    ivars.node,
                    Event::NavigatorPopped(ivars.start.get() + count),
                );
            }
        }
    }

    // SAFETY: the method matches the protocol's signature.
    unsafe impl UIGestureRecognizerDelegate for NavController {
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn gesture_should_begin(&self, _r: &UIGestureRecognizer) -> bool {
            self.viewControllers().count() > 1 && self.may_pop()
        }
    }
);

impl NavController {
    pub(crate) fn new(mtm: MainThreadMarker, node: NodeId) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(NavIvars {
            node,
            start: Cell::new(0),
            count: Cell::new(0),
        });
        // SAFETY: `init` is a valid initialiser of UINavigationController.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: both are weak references to `this`, which outlives them
        // (it owns the bar and the gesture).
        unsafe { this.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*this))) };
        if let Some(gesture) = this.interactivePopGestureRecognizer() {
            // Also weak; this decides when the edge swipe may pop.
            gesture.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*this)));
        }
        this.setNavigationBarHidden(true);
        this
    }

    /// Whether UIKit may pop by itself: back would pop this navigator, and
    /// this is its top controller.
    fn may_pop(&self) -> bool {
        BACK_TARGET.get() == Some(self.ivars().node) && self.presentedViewController().is_none()
    }

    /// Shows `screens`, the part of the stack from `start`.
    fn show(&self, start: usize, screens: &[Retained<ScreenController>], animated: bool) {
        self.ivars().start.set(start);
        self.ivars().count.set(screens.len());
        let current = self.viewControllers();
        let same = current.count() == screens.len()
            && current
                .iter()
                .zip(screens)
                .all(|(a, b)| std::ptr::eq(&*a, b.as_super()));
        if same {
            return;
        }
        let list: Vec<&UIViewController> = screens.iter().map(|s| s.as_super()).collect();
        self.setViewControllers_animated(&NSArray::from_slice(&list), animated);
    }
}

/// A navigator's controllers: its own, then one per modal shown.
pub(crate) struct NavStack {
    pub(crate) nav: Retained<NavController>,
    modals: RefCell<Vec<Retained<NavController>>>,
}

impl NavStack {
    pub(crate) fn new(mtm: MainThreadMarker, node: NodeId, view: &UIView) -> Self {
        let nav = NavController::new(mtm, node);
        if let Some(v) = nav.view() {
            v.setFrame(view.bounds());
            v.setAutoresizingMask(
                UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
            );
            view.addSubview(&v);
        }
        NavStack {
            nav,
            modals: RefCell::new(Vec::new()),
        }
    }

    /// Shows `screens`: from each modal on, in a controller presented full
    /// screen over the one below.
    pub(crate) fn set_stack(
        &self,
        mtm: MainThreadMarker,
        screens: &[Retained<ScreenController>],
        transition: nilk_core::Transition,
    ) {
        use nilk_core::Transition;
        let animated = !matches!(transition, Transition::None);
        // Split at each modal (the first screen never presents).
        let mut parts: Vec<(usize, Vec<Retained<ScreenController>>)> = Vec::new();
        for (i, s) in screens.iter().enumerate() {
            if i == 0 || s.modal() {
                parts.push((i, Vec::new()));
            }
            parts.last_mut().expect("a part").1.push(s.clone());
        }
        let mut modals = self.modals.borrow_mut();
        let keep = parts.len().saturating_sub(1);
        let dismissing = modals.len() > keep;
        if dismissing {
            let below: &UIViewController = if keep == 0 {
                self.nav.as_super().as_super()
            } else {
                modals[keep - 1].as_super().as_super()
            };
            // Dismisses the modal above `below` and any above that.
            below.dismissViewControllerAnimated_completion(
                animated && matches!(transition, Transition::Pop),
                None,
            );
            modals.truncate(keep);
        }
        let last = parts.len().saturating_sub(1);
        for (i, (start, part)) in parts.iter().enumerate() {
            let fresh = i > 0 && i > modals.len();
            let controller = if i == 0 {
                self.nav.clone()
            } else if fresh {
                let c = NavController::new(mtm, self.nav.ivars().node);
                c.setModalPresentationStyle(UIModalPresentationStyle::FullScreen);
                c
            } else {
                modals[i - 1].clone()
            };
            controller.show(*start, part, animated && i == last && !fresh && !dismissing);
            if i > 0 {
                // A modal's first screen closes it.
                // SAFETY: `nilkClose:` is an action of `NavController`; the
                // item doesn't retain its target, which outlives the item
                // (it shows it).
                let close = unsafe {
                    UIBarButtonItem::initWithBarButtonSystemItem_target_action(
                        UIBarButtonItem::alloc(mtm),
                        UIBarButtonSystemItem::Close,
                        Some(&controller),
                        Some(sel!(nilkClose:)),
                    )
                };
                part[0].navigationItem().setLeftBarButtonItem(Some(&close));
            }
            if fresh {
                let below: &UIViewController = if i == 1 {
                    self.nav.as_super().as_super()
                } else {
                    modals[i - 2].as_super().as_super()
                };
                below.presentViewController_animated_completion(
                    &controller,
                    animated && matches!(transition, Transition::Push),
                    None,
                );
                modals.push(controller);
            }
        }
    }

    /// Takes the navigator out of the controller hierarchy.
    pub(crate) fn tear_down(&self) {
        if !self
            .modals
            .borrow_mut()
            .drain(..)
            .collect::<Vec<_>>()
            .is_empty()
        {
            self.nav
                .dismissViewControllerAnimated_completion(false, None);
        }
        orphan(&self.nav);
    }
}

/// Removes `child` from its parent controller and its view from its
/// superview.
pub(crate) fn orphan(child: &UIViewController) {
    if child.parentViewController().is_some() {
        child.willMoveToParentViewController(None);
        child.removeFromParentViewController();
    }
    if let Some(v) = child.view() {
        v.removeFromSuperview();
    }
}

/// Makes `child` (whose view is in `view`) a child of the controller of the
/// nearest view above that has one, or of `root`.
pub(crate) fn adopt(child: &UIViewController, view: &UIView, root: &UIViewController) {
    if child.parentViewController().is_some() {
        return;
    }
    let mut at = view.superview();
    let parent = loop {
        let Some(v) = at else {
            break root.retain();
        };
        if let Some(c) = v
            .nextResponder()
            .and_then(|r| r.downcast::<UIViewController>().ok())
        {
            break c;
        }
        at = v.superview();
    };
    parent.addChildViewController(child);
    child.didMoveToParentViewController(Some(&parent));
}

pub(crate) struct TabsIvars {
    node: NodeId,
    /// The tab the core picked. The core sets it before it inserts the
    /// screens, and UIKit ignores an index past the tabs it has, so
    /// `insert` and `remove` apply it again.
    selected: Cell<usize>,
}

define_class!(
    /// A `Tabs`' tab bar controller; reports the tab the user picks.
    // SAFETY:
    // - UITabBarController can be subclassed; nothing is overridden.
    // - `NilkTabBarController` does not implement `Drop`.
    // - Main-thread-only, like UIViewController.
    #[unsafe(super(UITabBarController))]
    #[thread_kind = MainThreadOnly]
    #[name = "NilkTabBarController"]
    #[ivars = TabsIvars]
    pub(crate) struct TabsController;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for TabsController {}

    // SAFETY: the method matches the protocol's signature.
    unsafe impl UITabBarControllerDelegate for TabsController {
        #[unsafe(method(tabBarController:didSelectViewController:))]
        fn did_select(&self, tabs: &UITabBarController, _controller: &UIViewController) {
            let index = tabs.selectedIndex();
            // With more than five tabs, tapping **More** selects UIKit's own
            // list, whose index is NSNotFound: not one of our tabs.
            if !self
                .viewControllers()
                .is_some_and(|list| index < list.count())
            {
                return;
            }
            self.ivars().selected.set(index);
            send(self.ivars().node, Event::TabSelected(index));
        }
    }
);

impl TabsController {
    pub(crate) fn new(mtm: MainThreadMarker, node: NodeId, view: &UIView) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TabsIvars {
            node,
            selected: Cell::new(0),
        });
        // SAFETY: `init` is a valid initialiser of UITabBarController.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // A weak reference to itself.
        this.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*this)));
        if let Some(v) = this.view() {
            v.setFrame(view.bounds());
            v.setAutoresizingMask(
                UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
            );
            view.addSubview(&v);
        }
        this
    }

    /// Puts `screen` at `index` among the tabs.
    pub(crate) fn insert(&self, screen: &ScreenController, index: usize) {
        screen.set_in_tabs(true);
        let mut list = self.others(screen);
        list.insert(index.min(list.len()), screen.as_super().retain());
        self.set_tabs(&list);
    }

    pub(crate) fn remove(&self, screen: &ScreenController) {
        self.set_tabs(&self.others(screen));
    }

    /// The tabs other than `screen`.
    fn others(&self, screen: &ScreenController) -> Vec<Retained<UIViewController>> {
        self.viewControllers()
            .map(|a| a.to_vec())
            .unwrap_or_default()
            .into_iter()
            .filter(|c| !std::ptr::eq(&**c, screen.as_super()))
            .collect()
    }

    /// Sets the tabs, then the selected one again: UIKit keeps or resets
    /// its own selection when the list changes.
    fn set_tabs(&self, list: &[Retained<UIViewController>]) {
        let refs: Vec<&UIViewController> = list.iter().map(|c| &**c).collect();
        self.setViewControllers_animated(Some(&NSArray::from_slice(&refs)), false);
        self.show_selected();
    }

    /// Shows tab `index`, now or once its screen is inserted.
    pub(crate) fn select(&self, index: usize) {
        self.ivars().selected.set(index);
        self.show_selected();
    }

    fn show_selected(&self) {
        let index = self.ivars().selected.get();
        if self
            .viewControllers()
            .is_some_and(|list| index < list.count())
        {
            self.setSelectedIndex(index);
        }
    }
}

/// Sets a screen's title, and its tab's.
pub(crate) fn set_title(screen: &ScreenController, title: Option<&str>, tab: bool) {
    let title = title.map(NSString::from_str);
    if tab {
        if let Some(item) = screen.tabBarItem() {
            item.setTitle(title.as_deref());
        }
    } else {
        screen.setTitle(title.as_deref());
    }
}
