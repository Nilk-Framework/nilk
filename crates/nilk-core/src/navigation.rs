//! Stack navigation: [`Navigator`], [`use_navigator`] and
//! [`use_back_handler`].
//!
//! Routes are the app's own type, usually an enum, so pushing a screen with
//! the wrong parameters doesn't compile:
//!
//! ```ignore
//! #[derive(Clone, PartialEq)]
//! enum Route { Home, Details(u32) }
//!
//! ui! {
//!     Navigator(initial: Route::Home, builder: |route: &Route| match route {
//!         Route::Home => ui! { Home() },
//!         Route::Details(id) => ui! { Details(id: *id) },
//!     })
//! }
//!
//! // In a screen:
//! let nav = use_navigator::<Route>();
//! ui! { Button(label: "Open", on_pressed: move |_| nav.push(Route::Details(3))) }
//! ```
//!
//! Every screen on the stack stays mounted, keeping its state (signals,
//! scroll positions, text fields); only the top one is shown. On Android,
//! the back button pops the innermost navigator that can pop, after the
//! screen's own [`use_back_handler`]s.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::backend::{NodeKind, PropValue};
use crate::hooks::{provide_context, use_context, use_hook, use_signal};
use crate::layout::LayoutKind;
use crate::layout_widgets::Stack;
use crate::reactive::Signal;
use crate::widget::{Properties, Widget, component, element, key_string};
use crate::{StackFit, hooks};

type Builder<R> = Rc<dyn Fn(&R) -> Widget>;

/// A stack of screens, one per route; the top one is shown.
///
/// `initial` is the first route and `builder` makes a route's screen (both
/// required). Screens reach the navigator with [`use_navigator`].
pub struct Navigator<R: 'static> {
    initial: Option<R>,
    builder: Option<Builder<R>>,
    key: Option<String>,
}

impl<R: Clone + 'static> Navigator<R> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Navigator {
            initial: None,
            builder: None,
            key: None,
        }
    }

    /// The first route (used when the navigator mounts).
    pub fn initial(mut self, route: R) -> Self {
        self.initial = Some(route);
        self
    }

    /// Makes the screen for a route.
    pub fn builder<W: Into<Widget>>(mut self, f: impl Fn(&R) -> W + 'static) -> Self {
        self.builder = Some(Rc::new(move |r: &R| f(r).into()));
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl std::fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

impl<R: Clone + 'static> From<Navigator<R>> for Widget {
    fn from(n: Navigator<R>) -> Widget {
        let props = NavProps {
            initial: n
                .initial
                .expect("missing argument `initial` for `Navigator`: the first route"),
            builder: n
                .builder
                .expect("missing argument `builder` for `Navigator`: makes a route's screen"),
        };
        component(render_navigator::<R>, props).set_key(n.key)
    }
}

#[doc(hidden)]
pub struct NavProps<R: 'static> {
    initial: R,
    builder: Builder<R>,
}

impl<R: Clone> Clone for NavProps<R> {
    fn clone(&self) -> Self {
        NavProps {
            initial: self.initial.clone(),
            builder: self.builder.clone(),
        }
    }
}

impl<R: Clone + 'static> Properties for NavProps<R> {
    fn memo_eq(&self, _: &Self) -> bool {
        // The builder is a new closure on each render of the parent, maybe
        // capturing new values: render the screens again.
        false
    }
}

#[derive(Clone)]
struct Entry<R> {
    id: u64,
    route: R,
    /// Whether the screen is the top one (set by the navigator).
    shown: Rc<Cell<bool>>,
}

/// A navigator's stack, for its screens: from [`use_navigator`]. A `Copy`
/// handle, so it can go into any number of event handlers.
pub struct NavigatorHandle<R: 'static> {
    stack: Signal<Vec<Entry<R>>>,
    next: Signal<u64>,
}

impl<R> Clone for NavigatorHandle<R> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<R> Copy for NavigatorHandle<R> {}

impl<R: Clone + 'static> NavigatorHandle<R> {
    fn entry(&self, route: R) -> Entry<R> {
        let id = self.next.update(|n| {
            *n += 1;
            *n
        });
        Entry {
            id,
            route,
            shown: Rc::new(Cell::new(false)),
        }
    }

    /// Shows a new screen for `route` on top.
    pub fn push(&self, route: R) {
        let e = self.entry(route);
        self.stack.update(|s| s.push(e));
    }

    /// Removes the top screen, unless it is the only one: `false` then.
    pub fn pop(&self) -> bool {
        self.stack.update(|s| {
            if s.len() > 1 {
                s.pop();
                true
            } else {
                false
            }
        })
    }

    /// Whether there is a screen under the top one.
    pub fn can_pop(&self) -> bool {
        self.stack.with(|s| s.len() > 1)
    }

    /// Replaces the top screen with a new one for `route`.
    pub fn replace(&self, route: R) {
        let e = self.entry(route);
        self.stack.update(|s| {
            s.pop();
            s.push(e);
        });
    }

    /// Removes every screen but the first.
    pub fn pop_to_root(&self) {
        self.stack.update(|s| s.truncate(1));
    }

    /// The routes on the stack, bottom first. Reading it subscribes the
    /// component.
    pub fn routes(&self) -> Vec<R> {
        self.stack
            .with(|s| s.iter().map(|e| e.route.clone()).collect())
    }

    /// The top route. Reading it subscribes the component.
    pub fn current(&self) -> R {
        self.stack
            .with(|s| s.last().expect("a navigator has a screen").route.clone())
    }
}

/// The nearest [`Navigator`] above this component whose routes are `R`.
/// Call it while rendering, like other hooks.
///
/// # Panics
/// When there is none.
pub fn use_navigator<R: Clone + 'static>() -> NavigatorHandle<R> {
    use_context::<NavigatorHandle<R>>().unwrap_or_else(|| {
        panic!(
            "use_navigator::<{}>(): no Navigator with these routes above this component",
            std::any::type_name::<R>()
        )
    })
}

/// Whether a screen is the one shown: its own flag and its navigator's.
#[derive(Clone)]
struct Focus {
    on: Rc<Cell<bool>>,
    parent: Option<Rc<Focus>>,
}

impl Focus {
    fn focused(&self) -> bool {
        self.on.get() && self.parent.as_ref().is_none_or(|p| p.focused())
    }
}

fn surrounding_focus() -> Option<Rc<Focus>> {
    use_context::<Rc<Focus>>()
}

fn render_navigator<R: Clone + 'static>(p: NavProps<R>) -> Widget {
    let next = use_signal(|| 1u64);
    let initial = p.initial.clone();
    let stack = use_signal(move || {
        vec![Entry {
            id: 1,
            route: initial,
            shown: Rc::new(Cell::new(true)),
        }]
    });
    let nav = NavigatorHandle { stack, next };
    provide_context(nav);
    let focus = surrounding_focus();
    // Back pops this navigator, if it is shown and can pop.
    use_back_handler_with(focus.clone(), move || nav.pop());

    let entries = stack.get();
    let top = entries.len() - 1;
    let screens: Vec<Widget> = entries
        .into_iter()
        .enumerate()
        .map(|(i, e)| {
            let shown = i == top;
            e.shown.set(shown);
            let mut el = element("Screen", Some(NodeKind::View), LayoutKind::Box);
            if !shown {
                el.set_prop("hidden", PropValue::Bool(true));
            }
            el.children.push(component(
                render_screen::<R>,
                ScreenProps {
                    id: e.id,
                    route: e.route,
                    builder: p.builder.clone(),
                    shown: e.shown,
                    parent: focus.clone(),
                },
            ));
            el.key = Some(e.id.to_string());
            Widget::Element(Box::new(el))
        })
        .collect();
    Stack::new().fit(StackFit::Expand).children(screens).into()
}

#[doc(hidden)]
pub struct ScreenProps<R: 'static> {
    id: u64,
    route: R,
    builder: Builder<R>,
    shown: Rc<Cell<bool>>,
    parent: Option<Rc<Focus>>,
}

impl<R: Clone> Clone for ScreenProps<R> {
    fn clone(&self) -> Self {
        ScreenProps {
            id: self.id,
            route: self.route.clone(),
            builder: self.builder.clone(),
            shown: self.shown.clone(),
            parent: self.parent.clone(),
        }
    }
}

impl<R: Clone + 'static> Properties for ScreenProps<R> {
    fn memo_eq(&self, other: &Self) -> bool {
        // Showing or hiding a screen doesn't render it again (its `shown`
        // flag changes in place); a new builder does.
        self.id == other.id && Rc::ptr_eq(&self.builder, &other.builder)
    }
}

fn render_screen<R: Clone + 'static>(p: ScreenProps<R>) -> Widget {
    let focus = Rc::new(Focus {
        on: p.shown.clone(),
        parent: p.parent.clone(),
    });
    provide_context(focus);
    (p.builder)(&p.route)
}

// ---------------------------------------------------------------------------
// Back

/// Handles the back button (Android) while this component's screen is
/// shown: return `true` if it did something (closed a dialog, asked to
/// discard a form), `false` to let back do the usual (pop the screen, or
/// leave the app). Handlers deeper in the tree go first.
///
/// The closure is captured on the first render only, so read changing
/// values through signals.
#[track_caller]
pub fn use_back_handler(f: impl FnMut() -> bool + 'static) {
    let focus = surrounding_focus();
    use_back_handler_with(focus, f);
}

#[track_caller]
fn use_back_handler_with(focus: Option<Rc<Focus>>, f: impl FnMut() -> bool + 'static) {
    use_hook(move || {
        let scope = hooks::current_scope("use_back_handler");
        let shown = focus.map(|f| Rc::new(move || f.focused()) as hooks::ShownFn);
        hooks::add_back_handler(scope, shown, Rc::new(RefCell::new(f)));
    });
}

/// Runs the back handlers of shown screens, deepest first, until one
/// returns `true`.
pub(crate) fn back() -> bool {
    for handler in hooks::back_handlers() {
        if (handler.borrow_mut())() {
            return true;
        }
    }
    false
}
