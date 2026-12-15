//! Navigation: stacks of screens ([`Navigator`]), tabs ([`Tabs`]), and the
//! Flutter ([`PageRoute`], [`Navigator::of`]) and React Native
//! ([`StackNavigator`], [`use_navigation`]) ways to use them.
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
//! Screens are the platform's own: a `UINavigationController` on iOS, and
//! on Android a container with the platform's transitions and predictive
//! back. Every screen on the stack stays mounted, keeping its state
//! (signals, scroll positions, text fields); only the top one is shown. On
//! Android, the back button pops the innermost navigator that can pop,
//! after the screen's own [`use_back_handler`]s.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::StackFit;
use crate::backend::{EventKind, NodeId, NodeKind, PropValue, Transition};
use crate::hooks::{self, provide_context, use_context, use_effect, use_hook, use_signal};
use crate::layout::{Alignment, EdgeInsets, LayoutKind};
use crate::link::{LinkAction, LinkResolver, go_to};
use crate::reactive::Signal;
use crate::vdom::{Command, queue_command};
use crate::widget::{Event, Properties, Widget, component, element, flatten, key_string, props_of};

type Builder<R> = Rc<dyn Fn(&R) -> Widget>;
type Parser<R> = Rc<dyn Fn(&str) -> Option<Vec<R>>>;
type SavedFn<R> = Rc<dyn Fn() -> Signal<Vec<R>>>;
type OpenLink<R> = Rc<dyn Fn(NavigatorHandle<R>, R, bool)>;
type NodeCell = Rc<Cell<Option<NodeId>>>;

// ---------------------------------------------------------------------------
// Navigator

/// A stack of screens, one per route; the top one is shown.
///
/// `initial` is the first route and `builder` makes a route's screen (both
/// required). Screens reach the navigator with [`use_navigator`].
pub struct Navigator<R: 'static> {
    initial: Option<R>,
    builder: Option<Builder<R>>,
    key: Option<String>,
    header: bool,
    saved: Option<SavedFn<R>>,
    deep_link: Option<Parser<R>>,
    open_link: Option<OpenLink<R>>,
}

impl<R: Clone + 'static> Navigator<R> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Navigator {
            initial: None,
            builder: None,
            key: None,
            header: false,
            saved: None,
            deep_link: None,
            open_link: None,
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

    /// Shows the platform's header bar on every screen: the screen's title
    /// ([`use_screen_options`]) and a back button. Off by default; a
    /// screen can turn it on or off for itself.
    pub fn header(mut self, shown: bool) -> Self {
        self.header = shown;
        self
    }

    /// Opens the screens a deep link stands for: `parse` turns a URL (with
    /// one of the app's `url_schemes`) into the stack to show, bottom
    /// first, or `None` to leave it to others. A link that starts the app
    /// is the navigator's first stack; one that arrives later replaces the
    /// stack.
    pub fn deep_link(mut self, parse: impl Fn(&str) -> Option<Vec<R>> + 'static) -> Self {
        self.deep_link = Some(Rc::new(parse));
        self
    }

    /// How a [`Link`](crate::Link) href this navigator parsed changes the
    /// stack: called with the route and whether to replace, instead of
    /// push or replace. Used by `routes!` for tabs.
    #[doc(hidden)]
    pub fn open_link(mut self, open: impl Fn(NavigatorHandle<R>, R, bool) + 'static) -> Self {
        self.open_link = Some(Rc::new(open));
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl std::fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

impl<R: Clone + Serialize + DeserializeOwned + 'static> Navigator<R> {
    /// Keeps the stack's routes when Android stops the app in the
    /// background and restores them when it comes back, under `key` (like
    /// [`use_saved_signal`](crate::use_saved_signal)). Each screen starts
    /// afresh, apart from its own saved signals.
    pub fn saved(mut self, key: impl Into<String>) -> Self {
        let key = key.into();
        self.saved = Some(Rc::new(move || {
            crate::lifecycle::use_saved_signal::<Vec<R>>(&key, Vec::new)
        }));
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
            header: n.header,
            saved: n.saved,
            deep_link: n.deep_link,
            open_link: n.open_link,
        };
        component(render_navigator::<R>, props).set_key(n.key)
    }
}

#[doc(hidden)]
pub struct NavProps<R: 'static> {
    initial: R,
    builder: Builder<R>,
    header: bool,
    saved: Option<SavedFn<R>>,
    deep_link: Option<Parser<R>>,
    open_link: Option<OpenLink<R>>,
}

impl<R: Clone> Clone for NavProps<R> {
    fn clone(&self) -> Self {
        NavProps {
            initial: self.initial.clone(),
            builder: self.builder.clone(),
            header: self.header,
            saved: self.saved.clone(),
            deep_link: self.deep_link.clone(),
            open_link: self.open_link.clone(),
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
    /// Its `Screen` node, once mounted.
    node: NodeCell,
    /// Presented from the bottom ([`NavigatorHandle::present`]).
    modal: bool,
    /// The sender of `push_for_result`'s future (a
    /// `tokio::sync::oneshot::Sender<T>`), until a result is given. Dropped
    /// with the entry: the future then resolves to `None`.
    result: Rc<RefCell<Option<Box<dyn Any>>>>,
}

/// A navigator's stack, for its screens: from [`use_navigator`] (or
/// [`Navigator::of`]). A `Copy` handle, so it can go into any number of
/// event handlers.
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
    fn entry(&self, route: R, modal: bool) -> Entry<R> {
        let id = self.next.update(|n| {
            *n += 1;
            *n
        });
        Entry {
            id,
            route,
            shown: Rc::new(Cell::new(false)),
            node: Rc::new(Cell::new(None)),
            modal,
            result: Rc::new(RefCell::new(None)),
        }
    }

    fn open(&self, e: Entry<R>) {
        self.stack.update(|s| s.push(e));
    }

    fn open_for_result<T: Send + 'static>(
        &self,
        route: R,
        modal: bool,
    ) -> impl Future<Output = Option<T>> + Send + 'static {
        let (tx, rx) = tokio::sync::oneshot::channel::<T>();
        let e = self.entry(route, modal);
        *e.result.borrow_mut() = Some(Box::new(tx));
        self.open(e);
        async move { rx.await.ok() }
    }

    /// Shows a new screen for `route` on top.
    pub fn push(&self, route: R) {
        let e = self.entry(route, false);
        self.open(e);
    }

    /// Shows a new screen for `route` on top, and resolves to the value the
    /// screen gives [`pop_with`](Self::pop_with), or `None` if it is
    /// closed another way (back, `pop`). Run it in a task:
    ///
    /// ```ignore
    /// spawn_then(nav.push_for_result::<Note>(Route::Edit(id)), move |note| {
    ///     if let Some(note) = note { notes.update(|n| n.save(note)) }
    /// });
    /// ```
    pub fn push_for_result<T: Send + 'static>(
        &self,
        route: R,
    ) -> impl Future<Output = Option<T>> + Send + 'static {
        self.open_for_result(route, false)
    }

    /// Shows a new screen for `route` over the others, presented from the
    /// bottom (a modal: for a task the user finishes or cancels). Close it
    /// like any screen.
    pub fn present(&self, route: R) {
        let e = self.entry(route, true);
        self.open(e);
    }

    /// [`present`](Self::present) with a result, like
    /// [`push_for_result`](Self::push_for_result).
    pub fn present_for_result<T: Send + 'static>(
        &self,
        route: R,
    ) -> impl Future<Output = Option<T>> + Send + 'static {
        self.open_for_result(route, true)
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

    /// Removes the top screen, giving `value` to the
    /// [`push_for_result`](Self::push_for_result) that opened it. `false`
    /// if it is the only screen. A screen not opened for a result of type
    /// `T` is popped and the value dropped (with an error in the log).
    pub fn pop_with<T: 'static>(&self, value: T) -> bool {
        let slot = self.stack.with_peek(|s| match s.as_slice() {
            [.., _, top] => Some(top.result.clone()),
            _ => None,
        });
        let Some(slot) = slot else {
            return false;
        };
        match slot.borrow_mut().take() {
            Some(sender) => match sender.downcast::<tokio::sync::oneshot::Sender<T>>() {
                Ok(tx) => {
                    let _ = tx.send(value);
                }
                Err(_) => log::error!(
                    "pop_with::<{}>: the screen was opened for a result of another type",
                    std::any::type_name::<T>()
                ),
            },
            None => log::error!(
                "pop_with: the screen was not opened with push_for_result; the value is dropped"
            ),
        }
        self.pop()
    }

    /// Whether there is a screen under the top one.
    pub fn can_pop(&self) -> bool {
        self.stack.with(|s| s.len() > 1)
    }

    /// Replaces the top screen with a new one for `route`.
    pub fn replace(&self, route: R) {
        let e = self.entry(route, false);
        self.stack.update(|s| {
            s.pop();
            s.push(e);
        });
    }

    /// Removes every screen but the first.
    pub fn pop_to_root(&self) {
        self.stack.update(|s| s.truncate(1));
    }

    /// Replaces the whole stack with new screens for `routes`, bottom
    /// first. Nothing happens if `routes` is empty.
    pub fn reset(&self, routes: Vec<R>) {
        if routes.is_empty() {
            return;
        }
        let entries: Vec<Entry<R>> = routes.into_iter().map(|r| self.entry(r, false)).collect();
        self.stack.set(entries);
    }

    /// Removes the screens above the `index`th (0: the first).
    fn pop_to_index(&self, index: usize) {
        self.stack.update(|s| s.truncate(index + 1));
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
    let node: NodeCell = use_hook(|| Rc::new(Cell::new(None)));
    let saved = p.saved.as_ref().map(|f| f());
    let stack = use_signal(|| {
        let restored = saved.and_then(|s| {
            let routes = s.peek();
            (!routes.is_empty()).then_some(routes)
        });
        let linked = || {
            p.deep_link
                .as_ref()
                .and_then(|parse| take_start_link(parse))
        };
        let routes = restored
            .or_else(linked)
            .unwrap_or_else(|| vec![p.initial.clone()]);
        routes
            .into_iter()
            .enumerate()
            .map(|(i, route)| Entry {
                id: i as u64 + 1,
                route,
                shown: Rc::new(Cell::new(false)),
                node: Rc::new(Cell::new(None)),
                modal: false,
                result: Rc::new(RefCell::new(None)),
            })
            .collect::<Vec<_>>()
    });
    let next = use_signal(|| stack.with_peek(|s| s.len() as u64));
    let nav = NavigatorHandle { stack, next };
    provide_context(nav);
    let focus = surrounding_focus();
    let area = use_context::<Rc<Area>>();
    let reveal = use_context::<Rc<Reveal>>();

    // Links below open their hrefs here if the deep-link parser takes them.
    if let Some(parse) = p.deep_link.clone() {
        let parent = use_context::<Rc<LinkResolver>>();
        let reveal = reveal.clone();
        let open = p.open_link.clone();
        provide_context(LinkResolver::new(
            move |href, action| {
                let Some(route) = parse(href).and_then(|mut routes| routes.pop()) else {
                    return false;
                };
                match &open {
                    Some(open) => open(nav, route, action == LinkAction::Replace),
                    None => go_to(nav, route, action),
                }
                if let Some(reveal) = &reveal {
                    reveal.show();
                }
                true
            },
            parent,
        ));
    }

    // Back pops this navigator, if it is shown and can pop.
    let target = node.clone();
    let predict: hooks::PredictFn = Rc::new(move || {
        stack
            .with_peek(|s| s.len() > 1)
            .then(|| target.get())
            .flatten()
    });
    use_back_handler_with(focus.clone(), Some(predict), move || nav.pop());

    // A deep link while the app runs.
    let parse = p.deep_link.clone();
    let seen = use_hook(|| Rc::new(Cell::new(link_seq_at_mount())));
    use_effect(move || {
        let Some((seq, url)) = latest_link() else {
            return;
        };
        if seq <= seen.get() {
            return;
        }
        seen.set(seq);
        if let Some(routes) = parse
            .as_ref()
            .and_then(|parse| claim_link(seq, &url, parse))
        {
            nav.reset(routes);
            // Bring the link's screens forward if they are in a hidden tab.
            if let Some(reveal) = &reveal {
                reveal.show();
            }
        }
    });

    let entries = stack.get();
    let ids: Vec<u64> = entries.iter().map(|e| e.id).collect();
    let sent: Rc<RefCell<Vec<u64>>> = use_hook(|| Rc::new(RefCell::new(Vec::new())));
    if *sent.borrow() != ids {
        let old = sent.replace(ids.clone());
        let transition = match (old.last(), ids.last()) {
            (None, _) => Transition::None,
            (Some(o), Some(n)) if o == n => Transition::None,
            (_, Some(n)) if !old.contains(n) => Transition::Push,
            _ => Transition::Pop,
        };
        queue_command(Command::SetStack {
            navigator: node.clone(),
            screens: entries.iter().map(|e| e.node.clone()).collect(),
            transition,
        });
        if let Some(saved) = saved {
            saved.set(entries.iter().map(|e| e.route.clone()).collect());
        }
    }

    let top = entries.len() - 1;
    // The first screen never presents (as on iOS).
    let mut presented = false;
    let screens: Vec<Widget> = entries
        .into_iter()
        .enumerate()
        .map(|(i, e)| {
            e.shown.set(i == top);
            presented |= i > 0 && e.modal;
            component(
                render_screen_host::<R>,
                HostProps {
                    id: e.id,
                    route: e.route,
                    builder: p.builder.clone(),
                    shown: e.shown,
                    node: e.node,
                    modal: e.modal,
                    presented,
                    header: p.header,
                    focus: focus.clone(),
                    area: area.clone(),
                },
            )
            .set_key(Some(e.id.to_string()))
        })
        .collect();

    let mut el = element(
        "Navigator",
        Some(NodeKind::Navigator),
        LayoutKind::Stack {
            alignment: Alignment::TOP_LEFT,
            fit: StackFit::Expand,
        },
    );
    let attach = node.clone();
    el.attach = Some(Rc::new(move |id| attach.set(Some(id))));
    // The user popped natively (iOS): the platform already shows it.
    let on_pop = move |e: &Event| {
        if let Event::NavigatorPopped(left) = e {
            let left = (*left).max(1);
            if stack.with_peek(|s| s.len() > left) {
                sent.borrow_mut().truncate(left);
                stack.update(|s| s.truncate(left));
                if let Some(saved) = saved {
                    saved.set(stack.with_peek(|s| s.iter().map(|e| e.route.clone()).collect()));
                }
            }
        }
    };
    el.listeners
        .push((EventKind::NavigatorPop, Rc::new(RefCell::new(on_pop))));
    el.children = screens;
    Widget::Element(Box::new(el))
}

#[doc(hidden)]
pub struct HostProps<R: 'static> {
    id: u64,
    route: R,
    builder: Builder<R>,
    shown: Rc<Cell<bool>>,
    node: NodeCell,
    modal: bool,
    /// A modal, or above one: shown over the whole window.
    presented: bool,
    header: bool,
    focus: Option<Rc<Focus>>,
    area: Option<Rc<Area>>,
}

impl<R: Clone> Clone for HostProps<R> {
    fn clone(&self) -> Self {
        HostProps {
            id: self.id,
            route: self.route.clone(),
            builder: self.builder.clone(),
            shown: self.shown.clone(),
            node: self.node.clone(),
            modal: self.modal,
            presented: self.presented,
            header: self.header,
            focus: self.focus.clone(),
            area: self.area.clone(),
        }
    }
}

impl<R: Clone + 'static> Properties for HostProps<R> {
    fn memo_eq(&self, other: &Self) -> bool {
        // Showing or hiding a screen doesn't render it again (its `shown`
        // flag changes in place); a new builder does.
        self.id == other.id
            && self.header == other.header
            && self.presented == other.presented
            && Rc::ptr_eq(&self.builder, &other.builder)
    }
}

/// The `Screen` node of one entry, with its options. Its content is a
/// child component, so new options don't render the content again.
fn render_screen_host<R: Clone + 'static>(p: HostProps<R>) -> Widget {
    let options = use_signal(ScreenOptions::default);
    let insets = use_signal(|| EdgeInsets::ZERO);
    provide_context(Rc::new(Focus {
        on: p.shown.clone(),
        parent: p.focus.clone(),
    }));
    let area = Area::new(insets, Some(options), p.area.clone());
    provide_context(area.clone());
    provide_context(ScreenCtx { options });

    let o = options.get();
    let mut el = element("Screen", Some(NodeKind::Screen), LayoutKind::Box);
    if let Some(title) = o.title {
        el.set_prop("title", PropValue::Str(title));
    }
    if o.header.unwrap_or(p.header) {
        el.set_prop("header", PropValue::Bool(true));
    }
    if p.modal {
        el.set_prop("modal", PropValue::Bool(true));
    }
    if p.presented {
        // Over the whole window, not inside the navigator, which may sit
        // above a tab bar: from the navigator's top left, where the
        // platform puts it (the window's, on Android).
        el.set_prop("presented", PropValue::Bool(true));
        let window = hooks::use_window().size;
        el.layout.width = Some(crate::layout::Dimension::Dp(window.width));
        el.layout.height = Some(crate::layout::Dimension::Dp(window.height));
        el.layout.position = Some(crate::layout::Insets {
            left: Some(crate::layout::Dimension::Dp(0.0)),
            top: Some(crate::layout::Dimension::Dp(0.0)),
            right: None,
            bottom: None,
        });
    }
    let node = p.node.clone();
    el.attach = Some(Rc::new(move |id| {
        node.set(Some(id));
        SINKS.with_borrow_mut(|s| s.insert(id, insets));
    }));
    let content = component(
        render_screen_content::<R>,
        ContentProps {
            id: p.id,
            route: p.route,
            builder: p.builder,
        },
    );
    el.children.push(keyboard_padding(&area, content));
    Widget::Element(Box::new(el))
}

#[doc(hidden)]
pub struct ContentProps<R: 'static> {
    id: u64,
    route: R,
    builder: Builder<R>,
}

impl<R: Clone> Clone for ContentProps<R> {
    fn clone(&self) -> Self {
        ContentProps {
            id: self.id,
            route: self.route.clone(),
            builder: self.builder.clone(),
        }
    }
}

impl<R: Clone + 'static> Properties for ContentProps<R> {
    fn memo_eq(&self, other: &Self) -> bool {
        self.id == other.id && Rc::ptr_eq(&self.builder, &other.builder)
    }
}

fn render_screen_content<R: Clone + 'static>(p: ContentProps<R>) -> Widget {
    (p.builder)(&p.route)
}

// ---------------------------------------------------------------------------
// Screen options

/// How a screen of a [`Navigator`] is shown: its title, and whether it has
/// a header bar. Set with [`use_screen_options`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScreenOptions {
    title: Option<String>,
    header: Option<bool>,
    tab_icon: Option<String>,
    tab_selected_icon: Option<String>,
    avoid_keyboard: Option<bool>,
}

impl ScreenOptions {
    pub fn new() -> Self {
        ScreenOptions::default()
    }

    /// The title in the header bar (and, on iOS, the next screen's back
    /// button).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Shows or hides the header bar on this screen (the navigator's
    /// [`header`](Navigator::header) setting otherwise).
    pub fn header(mut self, shown: bool) -> Self {
        self.header = Some(shown);
        self
    }

    /// In a [`TabNavigator`], the tab's icon: see [`Tab::icon`].
    pub fn tab_icon(mut self, path: impl Into<String>) -> Self {
        self.tab_icon = Some(path.into());
        self
    }

    /// In a [`TabNavigator`], the tab's icon while it's selected: see
    /// [`Tab::selected_icon`].
    pub fn tab_selected_icon(mut self, path: impl Into<String>) -> Self {
        self.tab_selected_icon = Some(path.into());
        self
    }

    /// Whether the screen keeps its content above the soft keyboard: on by
    /// default, like Flutter's `Scaffold`. Its content gets a bottom
    /// padding as tall as the part of the keyboard over it, so a `Column`
    /// with an `Expanded` list keeps its button in view. Turn it off for a
    /// screen that handles the keyboard itself (with
    /// [`use_keyboard_inset`](crate::use_keyboard_inset)).
    ///
    /// Only the innermost screen avoids the keyboard: a tab holding a
    /// navigator leaves it to the navigator's screens.
    pub fn avoid_keyboard(mut self, avoid: bool) -> Self {
        self.avoid_keyboard = Some(avoid);
        self
    }

    /// `self` with the options `other` sets replacing these.
    fn merge(&self, other: &ScreenOptions) -> ScreenOptions {
        ScreenOptions {
            title: other.title.clone().or_else(|| self.title.clone()),
            header: other.header.or(self.header),
            tab_icon: other.tab_icon.clone().or_else(|| self.tab_icon.clone()),
            tab_selected_icon: other
                .tab_selected_icon
                .clone()
                .or_else(|| self.tab_selected_icon.clone()),
            avoid_keyboard: other.avoid_keyboard.or(self.avoid_keyboard),
        }
    }
}

#[derive(Clone, Copy)]
struct ScreenCtx {
    options: Signal<ScreenOptions>,
}

/// Sets the options of the screen this component is in: its title, its
/// header bar. Call it while rendering; the latest options apply.
pub fn use_screen_options(options: ScreenOptions) {
    let Some(ctx) = use_context::<ScreenCtx>() else {
        log::warn!("use_screen_options: not inside a Navigator's screen");
        return;
    };
    if ctx.options.with_peek(|o| *o != options) {
        ctx.options.set(options);
    }
}

// ---------------------------------------------------------------------------
// Insets and the safe area

/// The insets of a screen (bars covering its edges), and those of the
/// screens it is in.
struct Area {
    insets: Signal<EdgeInsets>,
    /// A navigator screen's options (whether it avoids the keyboard);
    /// `None` for a tab.
    options: Option<Signal<ScreenOptions>>,
    /// How many screens are mounted inside this one: the innermost avoid
    /// the keyboard.
    inner: Signal<usize>,
    parent: Option<Rc<Area>>,
}

impl Area {
    fn new(
        insets: Signal<EdgeInsets>,
        options: Option<Signal<ScreenOptions>>,
        parent: Option<Rc<Area>>,
    ) -> Rc<Area> {
        let inner = use_signal(|| 0);
        // Tell the screen around this one that it holds a screen.
        if let Some(outer) = parent.as_ref().map(|p| p.inner) {
            use_effect(move || {
                outer.set(outer.peek() + 1);
                crate::on_cleanup(move || {
                    // Both may be unmounting.
                    if outer.is_alive() {
                        outer.set(outer.peek().saturating_sub(1));
                    }
                });
            });
        }
        Rc::new(Area {
            insets,
            options,
            inner,
            parent,
        })
    }

    /// The part of the window's safe area `window` that is still unsafe
    /// inside this screen: what its bars (and the keyboard, when it pads
    /// for it) don't already cover.
    fn safe(&self, window: EdgeInsets) -> EdgeInsets {
        let outer = self.parent.as_ref().map_or(window, |p| p.safe(window));
        let i = self.insets.get();
        let keyboard = self.keyboard_pad(crate::use_keyboard_inset());
        EdgeInsets {
            left: (outer.left - i.left).max(0.0),
            top: (outer.top - i.top).max(0.0),
            right: (outer.right - i.right).max(0.0),
            bottom: (outer.bottom - i.bottom - keyboard).max(0.0),
        }
    }

    fn avoids_keyboard(&self) -> bool {
        self.inner.get() == 0
            && self
                .options
                .is_none_or(|o| o.with(|o| o.avoid_keyboard != Some(false)))
    }

    /// The bottom padding this screen's content gets for a `keyboard`
    /// that tall: the part of it that its bars and the screens around it
    /// don't already keep clear.
    fn keyboard_pad(&self, keyboard: f32) -> f32 {
        if keyboard <= 0.0 || !self.avoids_keyboard() {
            return 0.0;
        }
        let below =
            self.insets.get().bottom + self.parent.as_ref().map_or(0.0, |p| p.bottom(keyboard));
        (keyboard - below).max(0.0)
    }

    /// How far above the window's bottom edge this screen's content ends
    /// (its bars, its keyboard padding and those of the screens around it).
    fn bottom(&self, keyboard: f32) -> f32 {
        self.insets.get().bottom
            + self.keyboard_pad(keyboard)
            + self.parent.as_ref().map_or(0.0, |p| p.bottom(keyboard))
    }
}

/// Keeps its child above the soft keyboard: pads its bottom by the part
/// of the keyboard that the screens around it don't already keep clear.
/// Navigator and tab screens do this by themselves
/// ([`ScreenOptions::avoid_keyboard`]); use it in an app without a
/// navigator, or in a screen that turned that off. The React Native name.
///
/// `KeyboardAvoidingView::new().child(form)`
pub struct KeyboardAvoidingView {
    props: KeyboardAvoidingProps,
    key: Option<String>,
}

#[doc(hidden)]
#[derive(Clone)]
pub struct KeyboardAvoidingProps {
    child: Widget,
}

impl Properties for KeyboardAvoidingProps {
    fn memo_eq(&self, _: &Self) -> bool {
        // It holds a `Widget`, which never compares equal.
        false
    }
}

impl KeyboardAvoidingView {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        KeyboardAvoidingView {
            props: KeyboardAvoidingProps {
                child: Widget::Empty,
            },
            key: None,
        }
    }

    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.props.child = child.into();
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl std::fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

fn render_keyboard_avoiding(p: KeyboardAvoidingProps) -> Widget {
    let keyboard = crate::use_keyboard_inset();
    let below = use_context::<Rc<Area>>().map_or(0.0, |a| a.bottom(keyboard));
    let mut el = element("KeyboardAvoidingView", None, LayoutKind::Box);
    el.layout.padding.bottom = (keyboard - below).max(0.0);
    el.children.push(p.child);
    Widget::Element(Box::new(el))
}

impl From<KeyboardAvoidingView> for Widget {
    fn from(k: KeyboardAvoidingView) -> Widget {
        component(render_keyboard_avoiding, k.props).set_key(k.key)
    }
}

/// Holds a screen's content, padded above the keyboard. Always there, so
/// the keyboard opening doesn't mount the content again.
fn keyboard_padding(area: &Area, content: Widget) -> Widget {
    let mut el = element("KeyboardPadding", None, LayoutKind::Box);
    el.layout.padding.bottom = area.keyboard_pad(crate::use_keyboard_inset());
    el.children.push(content);
    Widget::Element(Box::new(el))
}

/// The safe area for the component rendering now: inside a screen with a
/// header or a tab bar, the edges those bars cover are safe.
pub(crate) fn safe_area(window: EdgeInsets) -> EdgeInsets {
    match use_context::<Rc<Area>>() {
        Some(area) => area.safe(window),
        None => window,
    }
}

thread_local! {
    /// The insets signal of each mounted screen node.
    static SINKS: RefCell<HashMap<NodeId, Signal<EdgeInsets>>> = RefCell::new(HashMap::new());
}

/// The backend reported new insets for screen `node`.
pub(crate) fn screen_insets_changed(node: NodeId, insets: EdgeInsets) {
    if let Some(signal) = SINKS.with_borrow(|s| s.get(&node).copied()) {
        signal.set(insets);
    }
}

pub(crate) fn screen_destroyed(node: NodeId) {
    SINKS.with_borrow_mut(|s| s.remove(&node));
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
    use_back_handler_with(focus, None, f);
}

#[track_caller]
fn use_back_handler_with(
    focus: Option<Rc<Focus>>,
    predict: Option<hooks::PredictFn>,
    f: impl FnMut() -> bool + 'static,
) {
    use_hook(move || {
        let scope = hooks::current_scope("use_back_handler");
        let shown = focus.map(|f| Rc::new(move || f.focused()) as hooks::ShownFn);
        hooks::add_back_handler(scope, shown, Rc::new(RefCell::new(f)), predict);
    });
}

/// Runs the back handlers of shown screens, deepest first, until one
/// returns `true`.
pub(crate) fn back() -> bool {
    for (handler, _) in hooks::back_handlers() {
        if (handler.borrow_mut())() {
            return true;
        }
    }
    false
}

/// The navigator back would pop, if no other handler comes first: for the
/// platform's predictive back.
pub(crate) fn back_target() -> Option<NodeId> {
    for (_, predict) in hooks::back_handlers() {
        // `None` is an app's own handler: it may do anything.
        if let Some(node) = predict?() {
            return Some(node);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Deep links

/// A link and its number.
type Link = Option<(u64, String)>;

// Already `const`; clippy 1.100 still flags them on Android.
thread_local! {
    /// The latest link, numbered.
    #[allow(clippy::missing_const_for_thread_local)]
    static LINK: RefCell<Option<Signal<Link>>> = const { RefCell::new(None) };
    /// The latest link a navigator opened (others then leave it).
    #[allow(clippy::missing_const_for_thread_local)]
    static CLAIMED: Cell<u64> = const { Cell::new(0) };
    /// Whether the app has rendered: links before that started it.
    #[allow(clippy::missing_const_for_thread_local)]
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

fn link_signal() -> Signal<Option<(u64, String)>> {
    LINK.with_borrow_mut(|l| *l.get_or_insert_with(|| Signal::new(None)))
}

/// A URL the app was opened with (one of its `url_schemes`): navigators
/// with a [`deep_link`](Navigator::deep_link) parser and
/// [`use_deep_link`]s get it. Platforms call this; see
/// `VirtualDom::open_url`.
pub(crate) fn open_url(url: &str) {
    let signal = link_signal();
    let seq = signal.with_peek(|l| l.as_ref().map_or(0, |(n, _)| *n)) + 1;
    signal.set(Some((seq, url.to_owned())));
}

/// Forgets the links and screens of an earlier app on this thread.
pub(crate) fn reset() {
    LINK.with_borrow_mut(|l| *l = None);
    CLAIMED.set(0);
    STARTED.set(false);
    SINKS.with_borrow_mut(HashMap::clear);
}

/// The app rendered for the first time: later links don't start it.
pub(crate) fn mark_started() {
    STARTED.set(true);
}

fn latest_link() -> Option<(u64, String)> {
    link_signal().get()
}

/// What a component mounting now has seen: links from before the first
/// render started the app, so components of the first render get them.
fn link_seq_at_mount() -> u64 {
    if STARTED.get() {
        link_signal().with_peek(|l| l.as_ref().map_or(0, |(n, _)| *n))
    } else {
        0
    }
}

fn claim_link<R>(seq: u64, url: &str, parse: &Parser<R>) -> Option<Vec<R>> {
    if CLAIMED.get() >= seq {
        return None;
    }
    let routes = parse(url).filter(|r| !r.is_empty())?;
    CLAIMED.set(seq);
    Some(routes)
}

/// The stack for the link that started the app, if `parse` takes it.
fn take_start_link<R>(parse: &Parser<R>) -> Option<Vec<R>> {
    if STARTED.get() {
        return None;
    }
    let (seq, url) = link_signal().peek()?;
    claim_link(seq, &url, parse)
}

/// Calls `f` with each URL the app is opened with (one of its
/// `url_schemes` in `Nilk.toml`) while this component is mounted,
/// including the one that started the app if the component is part of
/// its first screen.
#[track_caller]
pub fn use_deep_link(f: impl FnMut(&str) + 'static) {
    let seen = use_hook(|| Rc::new(Cell::new(link_seq_at_mount())));
    let f = use_hook(|| Rc::new(RefCell::new(f)));
    use_effect(move || {
        if let Some((seq, url)) = latest_link()
            && seq > seen.get()
        {
            seen.set(seq);
            (f.borrow_mut())(&url);
        }
    });
}

// ---------------------------------------------------------------------------
// Tabs

/// Screens with a tab bar, one shown at a time: the platform's own (a
/// `UITabBarController` on iOS, a bottom bar on Android). Its children are
/// [`Tab`]s. Each tab stays mounted while another is shown.
///
/// ```ignore
/// ui! {
///     Tabs(children: [
///         Tab(title: "Notes", child: NotesStack()),
///         Tab(title: "Settings", child: Settings()),
///     ])
/// }
/// ```
pub struct Tabs {
    children: Vec<Widget>,
    initial: usize,
    key: Option<String>,
}

impl Tabs {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Tabs {
            children: Vec::new(),
            initial: 0,
            key: None,
        }
    }

    /// The tabs: [`Tab`]s.
    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item: Into<Widget>>,
    {
        self.children = children.into_iter().map(Into::into).collect();
        self
    }

    /// The index of the tab shown first (default 0).
    pub fn initial(mut self, index: usize) -> Self {
        self.initial = index;
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl std::fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

impl From<Tabs> for Widget {
    fn from(t: Tabs) -> Widget {
        component(
            render_tabs,
            TabsProps {
                children: Rc::new(t.children),
                initial: t.initial,
            },
        )
        .set_key(t.key)
    }
}

#[doc(hidden)]
#[derive(Clone)]
pub struct TabsProps {
    children: Rc<Vec<Widget>>,
    initial: usize,
}

impl Properties for TabsProps {
    fn memo_eq(&self, _: &Self) -> bool {
        false
    }
}

/// One tab of [`Tabs`]: its `title` and `icon` in the tab bar, and its
/// `child`.
pub struct Tab {
    title: Option<String>,
    icon: Option<String>,
    selected_icon: Option<String>,
    child: Option<Widget>,
    key: Option<String>,
}

impl Tab {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Tab {
            title: None,
            icon: None,
            selected_icon: None,
            child: None,
            key: None,
        }
    }

    /// Its label in the tab bar.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Its icon in the tab bar, above the title: `path` within the app's
    /// assets, as for [`Image::asset`](crate::Image::asset). Use a
    /// single-colour PNG: the tab bar colours it (accent when selected,
    /// grey otherwise). It's drawn at 24 dp, so 72×72 px stays sharp.
    pub fn icon(mut self, path: impl Into<String>) -> Self {
        self.icon = Some(path.into());
        self
    }

    /// The icon while the tab is selected, such as a filled version of an
    /// outlined [`icon`](Self::icon). Without it, `icon` is used.
    pub fn selected_icon(mut self, path: impl Into<String>) -> Self {
        self.selected_icon = Some(path.into());
        self
    }

    /// What the tab shows.
    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.child = Some(child.into());
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl std::fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

impl From<Tab> for Widget {
    fn from(t: Tab) -> Widget {
        component(
            render_tab_def,
            TabDef {
                title: t.title.unwrap_or_default(),
                icon: t.icon,
                selected_icon: t.selected_icon,
                child: t.child.unwrap_or_default(),
            },
        )
        .set_key(t.key)
    }
}

/// A tab's definition, read by its [`Tabs`].
#[doc(hidden)]
#[derive(Clone)]
pub struct TabDef {
    title: String,
    icon: Option<String>,
    selected_icon: Option<String>,
    child: Widget,
}

impl Properties for TabDef {
    fn memo_eq(&self, _: &Self) -> bool {
        false
    }
}

fn render_tab_def(_: TabDef) -> Widget {
    log::error!("a Tab must be a child of Tabs");
    Widget::Empty
}

/// The [`Tabs`] a component is in: from [`use_tabs`].
#[derive(Clone, Copy)]
pub struct TabsHandle {
    selected: Signal<usize>,
}

impl TabsHandle {
    /// Shows the tab at `index`.
    pub fn select(&self, index: usize) {
        self.selected.set(index);
    }

    /// The index of the shown tab. Reading it subscribes the component.
    pub fn selected(&self) -> usize {
        self.selected.get()
    }
}

/// Shows the tab it is provided in, and the tabs that tab is in.
struct Reveal {
    selected: Signal<usize>,
    index: usize,
    parent: Option<Rc<Reveal>>,
}

impl Reveal {
    fn show(&self) {
        if self.selected.peek() != self.index {
            self.selected.set(self.index);
        }
        if let Some(parent) = &self.parent {
            parent.show();
        }
    }
}

/// The nearest [`Tabs`] above this component.
///
/// # Panics
/// When there is none.
pub fn use_tabs() -> TabsHandle {
    use_context::<TabsHandle>().expect("use_tabs(): no Tabs above this component")
}

fn render_tabs(p: TabsProps) -> Widget {
    let selected = use_signal(|| p.initial);
    provide_context(TabsHandle { selected });
    let focus = surrounding_focus();
    let area = use_context::<Rc<Area>>();
    let reveal = use_context::<Rc<Reveal>>();
    let shown: Rc<RefCell<Vec<Rc<Cell<bool>>>>> = use_hook(|| Rc::new(RefCell::new(Vec::new())));

    let mut items = Vec::new();
    for c in p.children.iter() {
        flatten(c, &mut items);
    }
    let defs: Vec<TabDef> = items
        .iter()
        .filter_map(|w| {
            let def = props_of::<TabDef>(w).cloned();
            if def.is_none() {
                log::error!("Tabs: every child must be a Tab");
            }
            def
        })
        .collect();
    let current = selected.get().min(defs.len().saturating_sub(1));
    let mut cells = shown.borrow_mut();
    while cells.len() < defs.len() {
        cells.push(Rc::new(Cell::new(false)));
    }
    let tabs: Vec<Widget> = defs
        .into_iter()
        .enumerate()
        .map(|(i, def)| {
            cells[i].set(i == current);
            component(
                render_tab_host,
                TabHostProps {
                    index: i,
                    selected: i == current,
                    title: def.title,
                    icon: def.icon,
                    selected_icon: def.selected_icon,
                    child: def.child,
                    shown: cells[i].clone(),
                    focus: focus.clone(),
                    area: area.clone(),
                    reveal: Rc::new(Reveal {
                        selected,
                        index: i,
                        parent: reveal.clone(),
                    }),
                },
            )
            .set_key(Some(i.to_string()))
        })
        .collect();
    drop(cells);

    let mut el = element(
        "Tabs",
        Some(NodeKind::Tabs),
        LayoutKind::Stack {
            alignment: Alignment::TOP_LEFT,
            fit: StackFit::Expand,
        },
    );
    el.set_prop("selected", PropValue::Int(current as i64));
    let on_select = move |e: &Event| {
        if let Event::TabSelected(i) = e {
            selected.set(*i);
        }
    };
    el.listeners
        .push((EventKind::TabSelect, Rc::new(RefCell::new(on_select))));
    el.children = tabs;
    Widget::Element(Box::new(el))
}

#[doc(hidden)]
#[derive(Clone)]
pub struct TabHostProps {
    index: usize,
    selected: bool,
    title: String,
    icon: Option<String>,
    selected_icon: Option<String>,
    child: Widget,
    shown: Rc<Cell<bool>>,
    focus: Option<Rc<Focus>>,
    area: Option<Rc<Area>>,
    reveal: Rc<Reveal>,
}

impl Properties for TabHostProps {
    fn memo_eq(&self, other: &Self) -> bool {
        // The child is a new widget each time Tabs renders: it is diffed.
        let _ = other;
        false
    }
}

fn render_tab_host(p: TabHostProps) -> Widget {
    let insets = use_signal(|| EdgeInsets::ZERO);
    provide_context(p.reveal.clone());
    provide_context(Rc::new(Focus {
        on: p.shown.clone(),
        parent: p.focus.clone(),
    }));
    let area = Area::new(insets, None, p.area.clone());
    provide_context(area.clone());
    let mut el = element("Screen", Some(NodeKind::Screen), LayoutKind::Box);
    el.set_prop("tab_title", PropValue::Str(p.title));
    if let Some(icon) = p.icon {
        el.set_prop("tab_icon", PropValue::Str(icon));
    }
    if let Some(icon) = p.selected_icon {
        el.set_prop("tab_selected_icon", PropValue::Str(icon));
    }
    if !p.selected {
        el.set_prop("hidden", PropValue::Bool(true));
    }
    el.attach = Some(Rc::new(move |id| {
        SINKS.with_borrow_mut(|s| s.insert(id, insets));
    }));
    let _ = p.index;
    el.children.push(keyboard_padding(&area, p.child));
    Widget::Element(Box::new(el))
}

// ---------------------------------------------------------------------------
// Flutter: Navigator.of(context).push(MaterialPageRoute(builder: ..))

/// A route that is its screen, for Flutter-style navigation:
/// `Navigator::of().push(PageRoute::new(|| ui! { Details(id: 3) }))`.
#[derive(Clone)]
pub struct PageRoute(Rc<dyn Fn() -> Widget>);

impl PageRoute {
    /// A route whose screen `build` makes.
    pub fn new<W: Into<Widget>>(build: impl Fn() -> W + 'static) -> Self {
        PageRoute(Rc::new(move || build().into()))
    }
}

impl Navigator<PageRoute> {
    /// The nearest Flutter-style navigator (one made with
    /// [`home`](Navigator::home)), like Flutter's `Navigator.of(context)`.
    /// Call it while rendering.
    ///
    /// # Panics
    /// When there is none.
    pub fn of() -> NavigatorHandle<PageRoute> {
        use_navigator::<PageRoute>()
    }

    /// The first screen, for a navigator of [`PageRoute`]s (Flutter's
    /// `MaterialApp(home: ..)`): `Navigator(home: || ui! { Home() })`.
    pub fn home<W: Into<Widget>>(self, build: impl Fn() -> W + 'static) -> Self {
        self.initial(PageRoute::new(build))
            .builder(|route: &PageRoute| (route.0)())
    }
}

// ---------------------------------------------------------------------------
// React Native: StackNavigator, use_navigation, use_route_params

/// A route of a [`StackNavigator`]: a screen's name and its params.
#[derive(Clone)]
pub struct NamedRoute {
    name: Rc<str>,
    params: Option<Rc<dyn Any>>,
}

impl NamedRoute {
    /// The screen `name` with `params` (`()` for none), as
    /// [`StackNavigator::deep_link`] returns them.
    pub fn new<P: 'static>(name: &str, params: P) -> Self {
        NamedRoute {
            name: name.into(),
            params: params_of(params),
        }
    }

    /// The screen's name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

fn params_of<P: 'static>(params: P) -> Option<Rc<dyn Any>> {
    if TypeId::of::<P>() == TypeId::of::<()>() {
        None
    } else {
        Some(Rc::new(params))
    }
}

/// A stack navigator with named screens, as in React Navigation:
///
/// ```ignore
/// rsx! {
///     <StackNavigator initial_route="Home">
///         <StackScreen name="Home" component={Home::new} />
///         <StackScreen name="Details" component={Details::new} />
///     </StackNavigator>
/// }
/// ```
///
/// Screens move with [`use_navigation`] and read their params with
/// [`use_route_params`]. Screens show a header with their name as the
/// title, unless `header` is `false` or their options say otherwise.
pub struct StackNavigator {
    initial_route: Option<String>,
    children: Vec<Widget>,
    header: bool,
    deep_link: Option<Parser<NamedRoute>>,
    key: Option<String>,
}

impl StackNavigator {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        StackNavigator {
            initial_route: None,
            children: Vec::new(),
            header: true,
            deep_link: None,
            key: None,
        }
    }

    /// The name of the first screen (default: the first [`StackScreen`]).
    pub fn initial_route(mut self, name: impl Into<String>) -> Self {
        self.initial_route = Some(name.into());
        self
    }

    /// The screens: [`StackScreen`]s.
    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item: Into<Widget>>,
    {
        self.children = children.into_iter().map(Into::into).collect();
        self
    }

    /// Whether screens have a header bar (default `true`).
    pub fn header(mut self, shown: bool) -> Self {
        self.header = shown;
        self
    }

    /// Like [`Navigator::deep_link`]: the screens a URL opens, with
    /// [`NamedRoute::new`].
    pub fn deep_link(mut self, parse: impl Fn(&str) -> Option<Vec<NamedRoute>> + 'static) -> Self {
        self.deep_link = Some(Rc::new(parse));
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl std::fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

impl From<StackNavigator> for Widget {
    fn from(n: StackNavigator) -> Widget {
        component(
            render_stack_navigator,
            StackProps {
                initial_route: n.initial_route,
                children: Rc::new(n.children),
                header: n.header,
                deep_link: n.deep_link,
            },
        )
        .set_key(n.key)
    }
}

#[doc(hidden)]
#[derive(Clone)]
pub struct StackProps {
    initial_route: Option<String>,
    children: Rc<Vec<Widget>>,
    header: bool,
    deep_link: Option<Parser<NamedRoute>>,
}

impl Properties for StackProps {
    fn memo_eq(&self, _: &Self) -> bool {
        false
    }
}

/// One screen of a [`StackNavigator`]: its `name`, the `component` that
/// makes it (`Home::new`, or any `Fn() -> impl Into<Widget>`), and its
/// `options`.
pub struct StackScreen {
    name: Option<String>,
    component: Option<Rc<dyn Fn() -> Widget>>,
    options: ScreenOptions,
}

impl StackScreen {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        StackScreen {
            name: None,
            component: None,
            options: ScreenOptions::default(),
        }
    }

    /// The name screens navigate to it by.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Makes the screen: `Home::new` for a `#[component] fn Home()`.
    pub fn component<W: Into<Widget>>(mut self, make: impl Fn() -> W + 'static) -> Self {
        self.component = Some(Rc::new(move || make().into()));
        self
    }

    /// Its title and header (the title defaults to the name).
    pub fn options(mut self, options: ScreenOptions) -> Self {
        self.options = options;
        self
    }
}

impl From<StackScreen> for Widget {
    fn from(s: StackScreen) -> Widget {
        let name = s.name.expect("missing argument `name` for `StackScreen`");
        let make = s
            .component
            .expect("missing argument `component` for `StackScreen`: makes the screen");
        component(
            render_screen_def,
            ScreenDef {
                name,
                make,
                options: s.options,
            },
        )
    }
}

#[doc(hidden)]
#[derive(Clone)]
pub struct ScreenDef {
    name: String,
    make: Rc<dyn Fn() -> Widget>,
    options: ScreenOptions,
}

impl Properties for ScreenDef {
    fn memo_eq(&self, _: &Self) -> bool {
        false
    }
}

fn render_screen_def(_: ScreenDef) -> Widget {
    log::error!("a StackScreen must be a child of StackNavigator");
    Widget::Empty
}

/// A screen's params, for [`use_route_params`].
#[derive(Clone)]
struct RouteParams(Option<Rc<dyn Any>>);

fn render_stack_navigator(p: StackProps) -> Widget {
    let mut items = Vec::new();
    for c in p.children.iter() {
        flatten(c, &mut items);
    }
    let defs: Vec<ScreenDef> = items
        .iter()
        .filter_map(|w| {
            let def = props_of::<ScreenDef>(w).cloned();
            if def.is_none() {
                log::error!("StackNavigator: every child must be a StackScreen");
            }
            def
        })
        .collect();
    let Some(first) = defs.first() else {
        log::error!("StackNavigator: no StackScreen");
        return Widget::Empty;
    };
    let initial = p
        .initial_route
        .clone()
        .unwrap_or_else(|| first.name.clone());
    let by_name: Rc<HashMap<String, ScreenDef>> =
        Rc::new(defs.iter().map(|d| (d.name.clone(), d.clone())).collect());
    let mut nav = Navigator::<NamedRoute>::new()
        .initial(NamedRoute {
            name: initial.as_str().into(),
            params: None,
        })
        .header(p.header)
        .builder(move |route: &NamedRoute| {
            let Some(def) = by_name.get(&*route.name) else {
                log::error!("StackNavigator: no screen named {:?}", &*route.name);
                return Widget::Empty;
            };
            provide_context(RouteParams(route.params.clone()));
            use_screen_options(
                ScreenOptions::new()
                    .title(def.name.clone())
                    .merge(&def.options),
            );
            (def.make)()
        });
    nav.deep_link = p.deep_link.clone();
    nav.into()
}

/// A [`StackNavigator`]'s stack, for its screens, with React Navigation's
/// names: from [`use_navigation`]. A `Copy` handle.
#[derive(Clone, Copy)]
pub struct Navigation {
    nav: NavigatorHandle<NamedRoute>,
}

/// The nearest [`StackNavigator`] above this component, like React
/// Navigation's `useNavigation()`.
///
/// # Panics
/// When there is none.
pub fn use_navigation() -> Navigation {
    let nav = use_context::<NavigatorHandle<NamedRoute>>()
        .expect("use_navigation(): no StackNavigator above this component");
    Navigation { nav }
}

impl Navigation {
    /// Goes to the screen `name` with `params` (`()` for none): back to it
    /// if it is on the stack (with the new params, if any), else pushed.
    pub fn navigate<P: 'static>(&self, name: &str, params: P) {
        let params = params_of(params);
        let found = self
            .nav
            .stack
            .with_peek(|s| s.iter().rposition(|e| &*e.route.name == name));
        match found {
            Some(i) => {
                self.nav.pop_to_index(i);
                if params.is_some() {
                    self.nav.stack.update(|s| s[i].route.params = params);
                }
            }
            None => self.nav.push(NamedRoute {
                name: name.into(),
                params,
            }),
        }
    }

    /// Pushes a new screen `name` with `params`, even if one is on the
    /// stack already.
    pub fn push<P: 'static>(&self, name: &str, params: P) {
        self.nav.push(NamedRoute::new(name, params));
    }

    /// Pushes `name` and resolves to what it passes to
    /// [`go_back_with`](Self::go_back_with) (see
    /// [`NavigatorHandle::push_for_result`]).
    pub fn push_for_result<T: Send + 'static, P: 'static>(
        &self,
        name: &str,
        params: P,
    ) -> impl Future<Output = Option<T>> + Send + 'static {
        self.nav.push_for_result(NamedRoute::new(name, params))
    }

    /// Presents `name` from the bottom, as a modal.
    pub fn present<P: 'static>(&self, name: &str, params: P) {
        self.nav.present(NamedRoute::new(name, params));
    }

    /// Replaces the current screen.
    pub fn replace<P: 'static>(&self, name: &str, params: P) {
        self.nav.replace(NamedRoute::new(name, params));
    }

    /// Closes the current screen: `false` if it is the first.
    pub fn go_back(&self) -> bool {
        self.nav.pop()
    }

    /// Closes the current screen with a result for
    /// [`push_for_result`](Self::push_for_result).
    pub fn go_back_with<T: 'static>(&self, value: T) -> bool {
        self.nav.pop_with(value)
    }

    /// Whether there is a screen to go back to.
    pub fn can_go_back(&self) -> bool {
        self.nav.can_pop()
    }

    /// Goes back to the first screen.
    pub fn pop_to_top(&self) {
        self.nav.pop_to_root();
    }

    /// Replaces the stack (React Navigation's `reset`).
    pub fn reset(&self, routes: Vec<NamedRoute>) {
        self.nav.reset(routes);
    }

    /// The current screen's name. Reading it subscribes the component.
    pub fn current(&self) -> String {
        self.nav.current().name.to_string()
    }
}

/// The params this [`StackNavigator`] screen was opened with, like React
/// Navigation's `route.params`: `None` if it got none, or not a `P`.
pub fn use_route_params<P: Clone + 'static>() -> Option<P> {
    use_context::<RouteParams>()
        .and_then(|RouteParams(params)| params?.downcast_ref::<P>().cloned())
}

/// Tabs with React Navigation's names: `TabNavigator` with `TabScreen`s.
///
/// ```ignore
/// rsx! {
///     <TabNavigator>
///         <TabScreen name="Notes" component={Notes::new} />
///         <TabScreen name="Settings" component={Settings::new} />
///     </TabNavigator>
/// }
/// ```
pub struct TabNavigator {
    children: Vec<Widget>,
    key: Option<String>,
}

impl TabNavigator {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        TabNavigator {
            children: Vec::new(),
            key: None,
        }
    }

    /// The tabs: [`TabScreen`]s.
    pub fn children<I>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item: Into<Widget>>,
    {
        self.children = children.into_iter().map(Into::into).collect();
        self
    }

    /// Key for list diffing.
    pub fn key(mut self, key: impl std::fmt::Display) -> Self {
        self.key = key_string(key);
        self
    }
}

/// One tab of a [`TabNavigator`]: its `name`, `component` and `options`
/// (the tab's label is the options' title, or the name).
pub type TabScreen = StackScreen;

impl From<TabNavigator> for Widget {
    fn from(n: TabNavigator) -> Widget {
        let mut items = Vec::new();
        for c in &n.children {
            flatten(c, &mut items);
        }
        let tabs: Vec<Widget> = items
            .iter()
            .filter_map(|w| props_of::<ScreenDef>(w).cloned())
            .map(|def| {
                let title = def.options.title.clone().unwrap_or(def.name.clone());
                let make = def.make.clone();
                let mut tab = Tab::new()
                    .title(title)
                    .child(crate::widget::component_fn(move || make()));
                tab.icon = def.options.tab_icon.clone();
                tab.selected_icon = def.options.tab_selected_icon.clone();
                tab.into()
            })
            .collect();
        Tabs::new().children(tabs).key_opt(n.key).into()
    }
}

impl Tabs {
    fn key_opt(mut self, key: Option<String>) -> Self {
        self.key = key;
        self
    }
}

/// React Navigation's `NavigationContainer`: in Nilk, navigators need no
/// container, so it only shows its child. It's here so code shaped like
/// React Navigation reads the same.
pub struct NavigationContainer {
    child: Option<Widget>,
}

impl NavigationContainer {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        NavigationContainer { child: None }
    }

    /// The navigator.
    pub fn child(mut self, child: impl Into<Widget>) -> Self {
        self.child = Some(child.into());
        self
    }
}

impl From<NavigationContainer> for Widget {
    fn from(c: NavigationContainer) -> Widget {
        c.child.unwrap_or_default()
    }
}
