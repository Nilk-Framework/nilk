//! The virtual DOM: owns component scopes, diffs renders and emits
//! [`Backend`] operations.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use taffy::{AvailableSpace, TaffyTree};

use crate::arena::Arena;
use crate::backend::{Backend, EventKind, NodeId, NodeKind, PropValue};
use crate::hooks::{self, HookSlot};
use crate::interactive::BoxFit;
use crate::layout::{
    Alignment, EdgeInsets, LayoutKind, LayoutSpec, Mode, Orientation, Rect, Size,
    builder_constraints, fitted_transform,
};
use crate::reactive::{self, ObserverKey, ScopeId, Signal};
use crate::style::{StyleProp, ViewTransform};
use crate::text::{TextLayout, TextWidthBasis};
use crate::widget::{
    AnyComponent, Event, Handler, Measure, VComponent, VElement, Widget, component,
};

/// Text measurements kept before the cache is cleared.
const TEXT_CACHE_LIMIT: usize = 4096;

/// What the platform reports about the window the app is shown in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowMetrics {
    /// Size of the root view in logical pixels.
    pub size: Size,
    /// Physical pixels per logical pixel.
    pub scale: f32,
    /// Insets covered by system UI (status bar, notch, home indicator).
    pub safe_area: EdgeInsets,
}

impl WindowMetrics {
    pub fn orientation(&self) -> Orientation {
        if self.size.width > self.size.height {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        }
    }
}

impl Default for WindowMetrics {
    fn default() -> Self {
        WindowMetrics {
            size: Size::ZERO,
            scale: 1.0,
            safe_area: EdgeInsets::ZERO,
        }
    }
}

/// What a measured Taffy leaf measures.
enum NodeCtx {
    Text(TextLayout),
    Native(NodeId),
    Intrinsic(Size),
}

/// A request from app code to the backend, run at the next flush.
pub(crate) enum Command {
    ScrollTo {
        node: NodeId,
        offset: f32,
        animated: bool,
    },
    /// A navigator's stack changed: its node and its screens' nodes, known
    /// once mounted.
    SetStack {
        navigator: Rc<Cell<Option<NodeId>>>,
        screens: Vec<Rc<Cell<Option<NodeId>>>>,
        transition: crate::Transition,
    },
}

thread_local! {
    // Already `const`; clippy 1.100 still flags it.
    #[allow(clippy::missing_const_for_thread_local)]
    static COMMANDS: std::cell::RefCell<Vec<Command>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Queues `command` for the next flush (app code calls this from event
/// handlers, after which a flush is scheduled).
pub(crate) fn queue_command(command: Command) {
    COMMANDS.with_borrow_mut(|c| c.push(command));
}

/// Core-side state of one element (native or layout-only).
struct NodeData {
    parent: Option<NodeId>,
    /// Element children, in order (fragments and components flattened).
    children: Vec<NodeId>,
    /// Whether the backend has a view for it.
    native: bool,
    taffy: taffy::NodeId,
    spec: LayoutSpec,
    /// Constraint modes received from the parent; `None` until styled.
    modes: Option<[Mode; 2]>,
    /// Expands along `[x, y]` when loosely constrained (its own wish, or a
    /// child's passed through).
    wants: [bool; 2],
    style: taffy::Style,
    /// Last frame sent to the backend.
    frame: Option<Rect>,
    /// Last transform sent to a `FittedBox`'s content.
    fitted: Option<ViewTransform>,
}

/// Rounds of memo/render/effect processing one flush may take before it
/// gives up (an effect that keeps writing the signals it reads).
const MAX_FLUSH_ROUNDS: usize = 100;

thread_local! {
    // Already `const`; clippy 1.100 still flags it.
    #[allow(clippy::missing_const_for_thread_local)]
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

struct Scope {
    parent: Option<ScopeId>,
    depth: u32,
    component: Rc<dyn AnyComponent>,
    hooks: Vec<HookSlot>,
    observer: ObserverKey,
    /// The last render. `Empty` while the scope is being diffed.
    rendered: Widget,
    /// Native node the scope's top-level nodes are children of.
    parent_node: NodeId,
}

/// Owns an app's component tree and keeps the native tree in sync with it.
///
/// One `VirtualDom` per thread at a time (the reactive runtime is
/// thread-local). Dropping it frees all reactive state.
pub struct VirtualDom {
    scopes: Arena<Scope>,
    root_scope: ScopeId,
    root_node: Option<NodeId>,
    next_node: u64,
    /// Event handlers, with the component they belong to (their owner
    /// while they run: tasks they spawn are that component's).
    handlers: HashMap<(NodeId, EventKind), (ScopeId, Handler)>,
    nodes: HashMap<NodeId, NodeData>,
    /// Mirror of each native view's children in the backend, in order.
    native_children: HashMap<NodeId, Vec<NodeId>>,
    taffy: TaffyTree<NodeCtx>,
    text_cache: TextCache,
    /// Taffy leaves whose text was set since the last layout: their natural
    /// sizes are measured together before it.
    pending_texts: Vec<taffy::NodeId>,
    window: WindowMetrics,
    /// What `use_window` reads.
    window_signal: Signal<WindowMetrics>,
    /// Native views whose children must be reconciled with the backend.
    dirty_native: BTreeSet<NodeId>,
    /// Nodes whose children changed.
    dirty_children: BTreeSet<NodeId>,
    /// Nodes whose layout spec changed.
    dirty_spec: BTreeSet<NodeId>,
    layout_dirty: bool,
    flush_requested: bool,
    /// Scopes already re-rendered in the current flush round.
    rendered_this_round: HashSet<ScopeId>,
    /// The text native text fields last reported, so the value they already
    /// show is not sent back to them.
    native_text: HashMap<NodeId, String>,
    /// The `value` each controlled text field was last rendered with.
    field_values: HashMap<NodeId, String>,
    /// Frames last reported to `Layout` handlers.
    reported_layout: HashMap<NodeId, Event>,
    /// Nodes whose `Layout` handler was (re)set since the last report.
    fresh_layout: HashSet<NodeId>,
    /// `Layout` events to dispatch after the current layout pass.
    pending_layout: Vec<(NodeId, Event)>,
    /// Content sizes last sent to scroll views.
    content_sizes: HashMap<NodeId, Size>,
    /// Content sizes to send after the frames of the current layout pass.
    pending_content: Vec<(NodeId, Size)>,
    /// Screen nodes (of navigators and tabs) and the insets their backend
    /// last reported: their content is laid out inside them.
    screens: HashMap<NodeId, EdgeInsets>,
    /// Ask the backend for every screen's insets at the next commit.
    insets_dirty: bool,
    /// The navigator back would pop, as last sent to the backend.
    back_target: Option<NodeId>,
}

enum Find {
    NotHere,
    Done(Option<NodeId>),
    Bubble,
}

impl VirtualDom {
    /// Creates a virtual DOM for the root widget, typically an app
    /// component (`App::new()`). Nothing is rendered until
    /// [`rebuild`](Self::rebuild).
    pub fn new(root: impl Into<Widget>) -> Self {
        let root: Widget = root.into();
        // The root scope only renders `root`; it reads no signals, so it
        // never re-renders.
        let Widget::Component(root_component) = component(move |()| root.clone(), ()) else {
            unreachable!()
        };
        // Links and screens of an earlier app on this thread are gone.
        crate::navigation::reset();
        ACTIVE.with(|active| {
            assert!(
                !active.replace(true),
                "only one VirtualDom may exist per thread at a time"
            );
        });
        let window_signal = Signal::new(WindowMetrics::default());
        hooks::set_window_signal(Some(window_signal));
        crate::lifecycle::set_app_state_signal(Some(Signal::new(crate::AppState::Active)));
        crate::color_scheme::set_signal(Some(Signal::new(crate::ColorScheme::Light)));
        crate::text_scale::set_signal(Some(Signal::new(1.0)));
        crate::keyboard::set_signal(Some(Signal::new(0.0)));
        let mut scopes = Arena::default();
        let root_scope = ScopeId(scopes.insert_with(|key| Scope {
            parent: None,
            depth: 0,
            component: root_component.component,
            hooks: Vec::new(),
            observer: reactive::create_scope_observer(ScopeId(key)),
            rendered: Widget::Empty,
            parent_node: NodeId(0),
        }));
        hooks::scope_created(root_scope, None);
        VirtualDom {
            scopes,
            root_scope,
            root_node: None,
            next_node: 0,
            handlers: HashMap::new(),
            nodes: HashMap::new(),
            native_children: HashMap::new(),
            taffy: {
                let mut t = TaffyTree::new();
                // Frames stay fractional; backends round to physical pixels.
                t.disable_rounding();
                t
            },
            text_cache: TextCache::default(),
            pending_texts: Vec::new(),
            window: WindowMetrics::default(),
            window_signal,
            dirty_native: BTreeSet::new(),
            dirty_children: BTreeSet::new(),
            dirty_spec: BTreeSet::new(),
            layout_dirty: false,
            flush_requested: false,
            rendered_this_round: HashSet::new(),
            native_text: HashMap::new(),
            field_values: HashMap::new(),
            reported_layout: HashMap::new(),
            fresh_layout: HashSet::new(),
            pending_layout: Vec::new(),
            content_sizes: HashMap::new(),
            pending_content: Vec::new(),
            screens: HashMap::new(),
            insets_dirty: false,
            back_target: None,
        }
    }

    /// Renders the app for the first time and mounts it, then runs effects.
    pub fn rebuild(&mut self, b: &mut dyn Backend) {
        assert!(self.root_node.is_none(), "rebuild called twice");
        let root = self.alloc_node();
        b.create_node(root, NodeKind::View);
        crate::stats::count!(VIEWS_CREATED);
        self.native_children.insert(root, Vec::new());
        let taffy = self.taffy.new_leaf(taffy::Style::default()).expect("taffy");
        self.nodes.insert(
            root,
            NodeData {
                parent: None,
                children: Vec::new(),
                native: true,
                taffy,
                spec: self.root_spec(),
                modes: None,
                wants: [false; 2],
                style: taffy::Style::default(),
                frame: None,
                fitted: None,
            },
        );
        self.dirty_spec.insert(root);
        self.root_node = Some(root);

        let sid = self.root_scope;
        self.scope_mut(sid).parent_node = root;
        let rendered = self.render_scope(sid);
        let tops = self.create(b, &rendered, sid, root);
        self.scope_mut(sid).rendered = rendered;
        for n in tops {
            self.insert(root, n, None);
        }
        self.commit(b);
        b.mount_root(root);
        let waker = b.hot_waker();
        crate::task::set_waker(waker.clone());
        #[cfg(feature = "hot-reload")]
        crate::hot::start(waker);
        // Not `flush`: mounting the whole app may take longer than a frame,
        // and that is no reason to warn.
        self.flush_inner(b);
        crate::navigation::mark_started();
    }

    /// The window the app is shown in, as last reported by the platform.
    pub fn window(&self) -> WindowMetrics {
        self.window
    }

    /// Reports a new window size, scale or safe area (e.g. after a
    /// rotation). Can be called before [`rebuild`](Self::rebuild); after
    /// it, re-lays out on the next flush, which this requests.
    pub fn set_window(&mut self, b: &mut dyn Backend, window: WindowMetrics) {
        if window == self.window {
            return;
        }
        self.window = window;
        self.window_signal.set(window);
        // Bars may change height (a rotation).
        self.insets_dirty = true;
        for &screen in self.screens.keys() {
            b.forget_measure(screen, false);
        }
        let Some(root) = self.root_node else {
            return;
        };
        let spec = self.root_spec();
        if let Some(n) = self.nodes.get_mut(&root) {
            n.spec = spec;
        }
        self.dirty_spec.insert(root);
        self.layout_dirty = true;
        self.schedule(b);
    }

    /// Forgets every text and control measurement and re-lays out on the
    /// next flush (which this requests). Platforms call it when text may
    /// render differently: views attached to a window for the first time,
    /// font scale changes, fonts registered.
    pub fn remeasure(&mut self, b: &mut dyn Backend) {
        self.text_cache.clear();
        for data in self.nodes.values() {
            match self.taffy.get_node_context(data.taffy) {
                Some(NodeCtx::Native(node)) => {
                    b.forget_measure(*node, false);
                    let _ = self.taffy.mark_dirty(data.taffy);
                }
                Some(_) => {
                    let _ = self.taffy.mark_dirty(data.taffy);
                }
                None => {}
            }
        }
        self.layout_dirty = true;
        self.schedule(b);
    }

    /// The platform has a new natural size for control `node`, measured
    /// after the backend answered [`Backend::measure_node`] from what it
    /// knew (a backend whose platform measures on another thread): the next
    /// [`flush`](Self::flush) lays it out again. Call `flush` after
    /// delivering the sizes.
    pub fn native_size_changed(&mut self, node: NodeId) {
        let Some(data) = self.nodes.get(&node) else {
            return;
        };
        let _ = self.taffy.mark_dirty(data.taffy);
        self.layout_dirty = true;
    }

    /// Like [`native_size_changed`](Self::native_size_changed), for
    /// [`Backend::screen_insets`]: the next [`flush`](Self::flush) asks
    /// every screen's insets again.
    pub fn screen_insets_changed(&mut self) {
        self.insets_dirty = true;
        self.layout_dirty = true;
    }

    fn root_spec(&self) -> LayoutSpec {
        LayoutSpec {
            width: Some(crate::layout::Dimension::Dp(self.window.size.width)),
            height: Some(crate::layout::Dimension::Dp(self.window.size.height)),
            ..LayoutSpec::new(LayoutKind::Box)
        }
    }

    /// The app was opened with `url` (one of its `url_schemes`): navigators
    /// with a deep link parser and `use_deep_link`s get it. Can be called
    /// before [`rebuild`](Self::rebuild), for the URL that starts the app;
    /// after it, requests a flush.
    pub fn open_url(&mut self, b: &mut dyn Backend, url: &str) {
        crate::navigation::open_url(url);
        if self.root_node.is_some() {
            self.schedule(b);
        }
    }

    /// Routes a native event to its handler, then asks the platform for a
    /// flush if the handler changed any state. Returns whether a handler
    /// was found.
    pub fn handle_event(&mut self, b: &mut dyn Backend, node: NodeId, event: Event) -> bool {
        crate::stats::count!(EVENTS);
        if let Event::TextChanged(text) = &event {
            // The field already shows this text: don't send it back.
            self.native_text.insert(node, text.clone());
        }
        let Some((scope, handler)) = self.handlers.get(&(node, event.kind())).cloned() else {
            log::warn!("{:?} on {node} has no handler", event.kind());
            return false;
        };
        let kind = event.kind();
        reactive::with_owner(scope, || {
            crate::user_action::handling(kind, || {
                reactive::untrack(|| (handler.borrow_mut())(&event))
            })
        });
        self.schedule(b);
        true
    }

    /// The back button (Android): runs the back handlers of the screens
    /// shown, deepest first, which pop navigators. `false` if none handled
    /// it: the platform does the usual (leaves the app).
    pub fn back(&mut self, b: &mut dyn Backend) -> bool {
        let handled = reactive::untrack(crate::navigation::back);
        self.schedule(b);
        handled
    }

    /// Tells the app whether it is in the foreground
    /// ([`use_app_state`](crate::use_app_state)).
    pub fn set_app_state(&mut self, b: &mut dyn Backend, state: crate::AppState) {
        if crate::lifecycle::set_app_state(state) {
            self.schedule(b);
        }
    }

    /// Tells the app whether the system is in light or dark mode
    /// ([`use_color_scheme`](crate::use_color_scheme)). Can be called
    /// before [`rebuild`](Self::rebuild), so the first render already has
    /// the right colors.
    pub fn set_color_scheme(&mut self, b: &mut dyn Backend, scheme: crate::ColorScheme) {
        if crate::color_scheme::set(scheme) {
            self.schedule(b);
        }
    }

    /// Reports the system's text size multiplier
    /// ([`use_text_scale`](crate::use_text_scale)): 1.0 by default. Can be
    /// called before [`rebuild`](Self::rebuild). After it, sends every
    /// text's layout again, so native views apply the new size, and
    /// re-measures.
    pub fn set_text_scale(&mut self, b: &mut dyn Backend, scale: f32) {
        if !crate::text_scale::set(scale) {
            return;
        }
        for (&node, data) in &self.nodes {
            if let Some(NodeCtx::Text(layout)) = self.taffy.get_node_context(data.taffy) {
                b.set_text_layout(node, layout);
            }
        }
        self.remeasure(b);
    }

    /// Reports how much of the window the soft keyboard covers, in logical
    /// pixels from its bottom edge (0: hidden): see
    /// [`use_keyboard_inset`](crate::use_keyboard_inset). Screens lay their
    /// content out above it. Can be called before
    /// [`rebuild`](Self::rebuild); after it, requests a flush.
    pub fn set_keyboard_inset(&mut self, b: &mut dyn Backend, inset: f32) {
        if crate::keyboard::set(inset) && self.root_node.is_some() {
            self.schedule(b);
        }
    }

    /// Runs the app's [`use_memory_warning`](crate::use_memory_warning)
    /// handlers: the system is low on memory.
    pub fn memory_warning(&mut self, b: &mut dyn Backend) {
        crate::lifecycle::memory_warning();
        self.schedule(b);
    }

    /// The app's [`use_saved_signal`](crate::use_saved_signal) values,
    /// encoded, for the platform to keep while it may stop the app (in
    /// Android's saved instance state).
    pub fn save_state(&self) -> Vec<u8> {
        crate::lifecycle::save()
    }

    /// Restores values from [`save_state`](Self::save_state). Call it
    /// before [`rebuild`](Self::rebuild), so the components that mount read
    /// them.
    pub fn restore_state(&mut self, saved: &[u8]) {
        crate::lifecycle::restore(saved);
    }

    /// Calls `request_flush` once if there is pending work and no flush is
    /// already requested. Call it after changing signals outside an event.
    pub fn schedule(&mut self, b: &mut dyn Backend) {
        // Recompute stale memos now: if none of them changed value, there
        // may be nothing to flush at all.
        reactive::process_memos();
        if !self.flush_requested && (reactive::has_pending_work() || self.has_pending_layout()) {
            self.flush_requested = true;
            b.request_flush();
        }
    }

    /// Applies all pending updates: recomputes memos, re-renders dirty
    /// components (parents first), patches the native tree, then runs
    /// effects. Repeats while effects cause more updates.
    pub fn flush(&mut self, b: &mut dyn Backend) {
        #[cfg(debug_assertions)]
        let started = std::time::Instant::now();
        self.flush_inner(b);
        #[cfg(debug_assertions)]
        {
            let took = started.elapsed();
            if took > std::time::Duration::from_millis(16) {
                log::warn!(
                    "flush took {:.1} ms (over one 60 Hz frame): move slow work \
                     into a task (`spawn`, `use_resource`)",
                    took.as_secs_f64() * 1000.0
                );
            }
        }
    }

    fn flush_inner(&mut self, b: &mut dyn Backend) {
        let started = crate::stats::start();
        crate::stats::count!(FLUSHES);
        // Results of async tasks change signals: apply them first.
        crate::task::drain();
        #[cfg(feature = "hot-reload")]
        if crate::hot::drain() {
            // New patches: every component renders again, keeping its state.
            for key in self.scopes.keys() {
                reactive::mark_scope_dirty(ScopeId(key));
            }
            self.flush_rounds(b);
            crate::hot::report();
            #[cfg(debug_assertions)]
            self.push_debug_snapshot(b);
            crate::stats::time!(FLUSH_NS, started);
            return;
        }
        self.flush_rounds(b);
        #[cfg(all(feature = "hot-reload", debug_assertions))]
        self.push_debug_snapshot(b);
        crate::stats::time!(FLUSH_NS, started);
    }

    #[cfg(all(feature = "hot-reload", debug_assertions))]
    fn push_debug_snapshot(&self, b: &dyn Backend) {
        let nodes = b.debug_tree();
        if let Ok(json) = serde_json::to_string(&nodes) {
            crate::hot::set_debug_snapshot(json);
        }
    }

    fn flush_rounds(&mut self, b: &mut dyn Backend) {
        self.flush_requested = false;
        for _ in 0..MAX_FLUSH_ROUNDS {
            reactive::process_memos();
            let dirty = reactive::take_dirty_scopes();
            self.rendered_this_round.clear();
            let mut order: Vec<(u32, ScopeId)> = dirty
                .into_iter()
                .filter_map(|sid| self.scopes.get(sid.0).map(|s| (s.depth, sid)))
                .collect();
            order.sort();
            for (_, sid) in order {
                if self.scopes.contains(sid.0) && !self.rendered_this_round.contains(&sid) {
                    let after = self.anchor_after_scope(sid);
                    self.rerender(b, sid, after);
                }
            }
            self.commit(b);
            self.run_commands(b);
            self.dispatch_layout_events();
            reactive::run_effects();
            let pending =
                !self.pending_layout.is_empty() || COMMANDS.with_borrow(|c| !c.is_empty());
            if !reactive::has_pending_work() && !pending {
                self.restore_rejected_text(b);
                let target = crate::navigation::back_target();
                if target != self.back_target {
                    self.back_target = target;
                    b.set_back_target(target);
                }
                return;
            }
        }
        log::error!(
            "flush did not settle after {MAX_FLUSH_ROUNDS} rounds: an effect keeps \
             changing the signals it reads"
        );
    }

    /// Destroys every native node and unmounts every component.
    pub fn unmount(&mut self, b: &mut dyn Backend) {
        let Some(root) = self.root_node.take() else {
            return;
        };
        let sid = self.root_scope;
        let rendered = std::mem::take(&mut self.scope_mut(sid).rendered);
        self.destroy_tree(b, &rendered);
        self.unmount_scope(sid);
        b.destroy_node(root);
        crate::stats::count!(VIEWS_DESTROYED);
        self.nodes.clear();
        self.native_children.clear();
        self.handlers.clear();
        self.taffy.clear();
    }

    // -----------------------------------------------------------------------
    // Scopes

    fn scope(&self, sid: ScopeId) -> &Scope {
        self.scopes.get(sid.0).expect("scope was unmounted")
    }

    fn scope_mut(&mut self, sid: ScopeId) -> &mut Scope {
        self.scopes.get_mut(sid.0).expect("scope was unmounted")
    }

    fn new_scope(
        &mut self,
        parent: ScopeId,
        component: Rc<dyn AnyComponent>,
        parent_node: NodeId,
    ) -> ScopeId {
        let depth = self.scope(parent).depth + 1;
        let sid = ScopeId(self.scopes.insert_with(|key| Scope {
            parent: Some(parent),
            depth,
            component,
            hooks: Vec::new(),
            observer: reactive::create_scope_observer(ScopeId(key)),
            rendered: Widget::Empty,
            parent_node,
        }));
        hooks::scope_created(sid, Some(parent));
        sid
    }

    fn render_scope(&mut self, sid: ScopeId) -> Widget {
        let scope = self.scope_mut(sid);
        let component = scope.component.clone();
        let observer = scope.observer;
        let hooks = std::mem::take(&mut scope.hooks);
        // A scope with no hook slots (first render, or after a panic lost
        // them) initialises its hooks from scratch.
        let first_render = hooks.is_empty();
        crate::stats::count!(RENDERS);
        let (node, hooks) = hooks::with_hooks(sid, hooks, first_render, || {
            reactive::with_owner(sid, || {
                reactive::run_tracked(Some(observer), || component.render())
            })
        });
        self.scope_mut(sid).hooks = hooks;
        self.rendered_this_round.insert(sid);
        log::trace!("rendered {}", component.name());
        node
    }

    /// Re-renders `sid` and patches its output in place. `after` is the
    /// native node following the scope's output (`None`: end of parent).
    fn rerender(&mut self, b: &mut dyn Backend, sid: ScopeId, after: Option<NodeId>) {
        let new = self.render_scope(sid);
        let old = std::mem::take(&mut self.scope_mut(sid).rendered);
        let parent = self.scope(sid).parent_node;
        self.diff(b, &old, &new, sid, parent, after);
        self.scope_mut(sid).rendered = new;
    }

    fn unmount_scope(&mut self, sid: ScopeId) {
        if let Some(scope) = self.scopes.remove(sid.0) {
            reactive::dispose_scope(sid, scope.observer);
            hooks::scope_removed(sid);
        }
    }

    // -----------------------------------------------------------------------
    // Native tree helpers

    fn alloc_node(&mut self) -> NodeId {
        self.next_node += 1;
        NodeId(self.next_node)
    }

    /// Inserts (or moves) element `child` into element `parent` before
    /// `before` (`None`: append). Only the core tree changes here; native
    /// views are reconciled in [`commit`](Self::commit).
    fn insert(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) {
        if before == Some(child) {
            return;
        }
        let list = &mut self
            .nodes
            .get_mut(&parent)
            .expect("unknown parent")
            .children;
        if let Some(pos) = list.iter().position(|&c| c == child) {
            let already_there = match before {
                Some(anchor) => list.get(pos + 1) == Some(&anchor),
                None => pos + 1 == list.len(),
            };
            if already_there {
                return;
            }
            list.remove(pos);
        }
        let index = match before {
            Some(anchor) => list
                .iter()
                .position(|&c| c == anchor)
                .expect("anchor is not a child of parent"),
            None => list.len(),
        };
        list.insert(index, child);
        self.nodes.get_mut(&child).expect("unknown child").parent = Some(parent);
        self.dirty_children.insert(parent);
        if let Some(container) = self.native_container(parent) {
            self.dirty_native.insert(container);
        }
    }

    /// Takes `child` out of `parent`, removing its native views from the
    /// backend right away (they are destroyed next).
    fn detach(&mut self, b: &mut dyn Backend, parent: NodeId, child: NodeId) {
        if let Some(p) = self.nodes.get_mut(&parent) {
            p.children.retain(|&c| c != child);
        }
        self.dirty_children.insert(parent);
        if let Some(container) = self.native_container(parent) {
            let mut views = Vec::new();
            self.flatten_natives(child, &mut views);
            let list = self.native_children.get_mut(&container);
            if let Some(list) = list {
                for v in views {
                    if let Some(pos) = list.iter().position(|&c| c == v) {
                        list.remove(pos);
                        b.remove_child(container, v);
                    }
                }
            }
        }
        if let Some(c) = self.nodes.get_mut(&child) {
            c.parent = None;
        }
    }

    /// The native view that `node`'s native descendants are children of:
    /// `node` itself if it has a view, else its nearest native ancestor.
    /// `None` while `node` is not attached to one.
    fn native_container(&self, mut node: NodeId) -> Option<NodeId> {
        loop {
            let data = self.nodes.get(&node)?;
            if data.native {
                return Some(node);
            }
            node = data.parent?;
        }
    }

    /// The native views at the top of `node`'s subtree: `node` if it has
    /// one, else those of its children, in order.
    fn flatten_natives(&self, node: NodeId, out: &mut Vec<NodeId>) {
        let Some(data) = self.nodes.get(&node) else {
            return;
        };
        if data.native {
            out.push(node);
        } else {
            for &c in &data.children {
                self.flatten_natives(c, out);
            }
        }
    }

    fn first_node(&self, node: &Widget) -> Option<NodeId> {
        match node {
            Widget::Empty => None,
            Widget::Element(e) => e.id.get(),
            Widget::Fragment(f) => self.first_node_in(&f.children),
            Widget::Component(c) => c
                .scope
                .get()
                .and_then(|sid| self.scopes.get(sid.0))
                .and_then(|s| self.first_node(&s.rendered)),
        }
    }

    fn first_node_in(&self, nodes: &[Widget]) -> Option<NodeId> {
        nodes.iter().find_map(|n| self.first_node(n))
    }

    /// All top-level native nodes of `node`, in order.
    fn top_nodes(&self, node: &Widget, out: &mut Vec<NodeId>) {
        match node {
            Widget::Empty => {}
            Widget::Element(e) => out.extend(e.id.get()),
            Widget::Fragment(f) => f.children.iter().for_each(|c| self.top_nodes(c, out)),
            Widget::Component(c) => {
                if let Some(scope) = c.scope.get().and_then(|sid| self.scopes.get(sid.0)) {
                    self.top_nodes(&scope.rendered, out);
                }
            }
        }
    }

    /// The native node right after the output of `sid`, found by looking at
    /// the siblings of its component node in the ancestors' renders.
    fn anchor_after_scope(&self, sid: ScopeId) -> Option<NodeId> {
        let parent = self.scope(sid).parent?;
        match self.find_after(&self.scope(parent).rendered, sid) {
            Find::Done(anchor) => anchor,
            Find::Bubble => self.anchor_after_scope(parent),
            Find::NotHere => {
                log::error!("{sid:?} not found in its parent's render");
                None
            }
        }
    }

    fn find_after(&self, node: &Widget, target: ScopeId) -> Find {
        match node {
            Widget::Component(c) if c.scope.get() == Some(target) => Find::Bubble,
            Widget::Component(_) | Widget::Empty => Find::NotHere,
            // Reaching the end of a native element's children: append.
            Widget::Element(e) => match self.find_in(&e.children, target) {
                Find::Bubble => Find::Done(None),
                other => other,
            },
            Widget::Fragment(f) => self.find_in(&f.children, target),
        }
    }

    fn find_in(&self, nodes: &[Widget], target: ScopeId) -> Find {
        for (i, node) in nodes.iter().enumerate() {
            match self.find_after(node, target) {
                Find::NotHere => continue,
                Find::Bubble => {
                    return match self.first_node_in(&nodes[i + 1..]) {
                        Some(n) => Find::Done(Some(n)),
                        None => Find::Bubble,
                    };
                }
                done => return done,
            }
        }
        Find::NotHere
    }

    // -----------------------------------------------------------------------
    // Commit: native children, styles, layout, frames

    /// Runs the commands app code queued (scrolling), now that the views
    /// they target exist and are laid out.
    fn run_commands(&mut self, b: &mut dyn Backend) {
        for command in COMMANDS.with_borrow_mut(std::mem::take) {
            match command {
                Command::ScrollTo {
                    node,
                    offset,
                    animated,
                } => {
                    if self.nodes.contains_key(&node) {
                        b.scroll_to(node, offset, animated);
                    }
                }
                Command::SetStack {
                    navigator,
                    screens,
                    transition,
                } => {
                    let screens: Option<Vec<NodeId>> = screens.iter().map(|s| s.get()).collect();
                    match (navigator.get(), screens) {
                        (Some(nav), Some(screens)) if self.nodes.contains_key(&nav) => {
                            b.set_stack(nav, &screens, transition);
                        }
                        _ => log::error!("navigator stack set before its screens were mounted"),
                    }
                }
            }
        }
    }

    /// Text fields whose edit was not followed by a render (the app kept
    /// its value: it rejected the edit) get their value back.
    fn restore_rejected_text(&mut self, b: &mut dyn Backend) {
        for (node, shown) in std::mem::take(&mut self.native_text) {
            match self.field_values.get(&node) {
                Some(value) if *value != shown => {
                    b.set_prop(node, "value", &PropValue::Str(value.clone()));
                }
                Some(_) => {}
                // Uncontrolled: the field keeps its own text.
                None => {}
            }
        }
    }

    /// Calls `Layout` handlers for the frames the last layout pass changed.
    fn dispatch_layout_events(&mut self) {
        for (node, event) in std::mem::take(&mut self.pending_layout) {
            if let Some((scope, handler)) = self.handlers.get(&(node, EventKind::Layout)).cloned() {
                reactive::with_owner(scope, || {
                    reactive::untrack(|| (handler.borrow_mut())(&event))
                });
            }
        }
    }

    fn has_pending_layout(&self) -> bool {
        !self.pending_layout.is_empty()
            || COMMANDS.with_borrow(|c| !c.is_empty())
            || self.layout_dirty
            || !self.dirty_native.is_empty()
            || !self.dirty_children.is_empty()
            || !self.dirty_spec.is_empty()
    }

    /// Applies the structural changes of the last diff to the backend and
    /// the layout tree, then lays out and sends changed frames.
    fn commit(&mut self, b: &mut dyn Backend) {
        for container in std::mem::take(&mut self.dirty_native) {
            if self.nodes.contains_key(&container) {
                self.reconcile_native(b, container);
            }
        }
        if std::mem::take(&mut self.insets_dirty) {
            self.update_screen_insets(b);
        }
        let changed = std::mem::take(&mut self.dirty_children);
        for &node in &changed {
            if let Some(data) = self.nodes.get(&node) {
                let kids: Vec<taffy::NodeId> =
                    data.children.iter().map(|c| self.nodes[c].taffy).collect();
                self.taffy
                    .set_children(data.taffy, &kids)
                    .expect("taffy set_children");
                self.layout_dirty = true;
            }
        }
        let specs = std::mem::take(&mut self.dirty_spec);
        let mut restyle: BTreeSet<NodeId> = changed.union(&specs).copied().collect();
        for &node in changed.union(&specs) {
            self.update_wants(node, &mut restyle);
        }
        // Ascending ids visit parents before the children created after
        // them; a node whose parent is not styled yet is reached from it.
        for node in restyle {
            if self.nodes.contains_key(&node) {
                self.restyle(node, specs.contains(&node));
            }
        }
        self.layout(b);
    }

    /// Asks the backend for each screen's insets; a screen whose insets
    /// changed lays its content out again inside the new ones, and its
    /// navigator hears about them (for the `SafeArea`s inside).
    fn update_screen_insets(&mut self, b: &mut dyn Backend) {
        let mut ids: Vec<NodeId> = self.screens.keys().copied().collect();
        ids.sort();
        for id in ids {
            let insets = b.screen_insets(id);
            if self.screens.get(&id) == Some(&insets) {
                continue;
            }
            self.screens.insert(id, insets);
            if let Some(data) = self.nodes.get_mut(&id) {
                data.spec.padding = insets;
                self.dirty_spec.insert(id);
            }
            crate::navigation::screen_insets_changed(id, insets);
        }
    }

    /// Recomputes whether `node` wants to fill (from its spec and its
    /// children's wishes), and its ancestors' while it changes. Nodes whose
    /// wish changed are added to `restyle`.
    fn update_wants(&mut self, mut node: NodeId, restyle: &mut BTreeSet<NodeId>) {
        while let Some(data) = self.nodes.get(&node) {
            let wants = [0, 1].map(|a| {
                data.spec.size(a).is_none()
                    && (data.spec.wants_fill(a)
                        || (data.spec.passes_fill(a)
                            && data.children.iter().any(|c| {
                                let c = &self.nodes[c];
                                // Positioned children are out of the flow.
                                c.wants[a] && c.spec.position.is_none()
                            })))
            });
            let parent = data.parent;
            let data = self.nodes.get_mut(&node).expect("node");
            if data.wants == wants {
                return;
            }
            data.wants = wants;
            restyle.insert(node);
            match parent {
                Some(p) => node = p,
                None => return,
            }
        }
    }

    /// Makes the backend's children of native view `container` match the
    /// core tree (layout-only nodes flattened), moving as few as possible.
    fn reconcile_native(&mut self, b: &mut dyn Backend, container: NodeId) {
        let mut desired = Vec::new();
        for &c in &self.nodes[&container].children {
            self.flatten_natives(c, &mut desired);
        }
        let mut current = self.native_children.remove(&container).unwrap_or_default();
        let wanted: HashSet<NodeId> = desired.iter().copied().collect();
        current.retain(|&n| {
            let keep = wanted.contains(&n);
            if !keep {
                b.remove_child(container, n);
            }
            keep
        });
        if current.is_empty() {
            for &n in &desired {
                native_insert(b, &mut current, container, n, None);
            }
        } else if current != desired {
            const NEW: usize = usize::MAX;
            let pos: HashMap<NodeId, usize> =
                current.iter().enumerate().map(|(i, &n)| (n, i)).collect();
            let source: Vec<usize> = desired
                .iter()
                .map(|n| pos.get(n).copied().unwrap_or(NEW))
                .collect();
            let stay = longest_increasing_subsequence(&source, NEW);
            let mut anchor = None;
            for j in (0..desired.len()).rev() {
                if source[j] == NEW || !stay.contains(&j) {
                    native_insert(b, &mut current, container, desired[j], anchor);
                }
                anchor = Some(desired[j]);
            }
        }
        self.native_children.insert(container, current);
    }

    /// Recomputes `node`'s Taffy style from its spec and its parent, then
    /// that of children whose constraints may have changed (all of them if
    /// `force_children`, e.g. after the node's own spec changed).
    fn restyle(&mut self, node: NodeId, force_children: bool) {
        let data = &self.nodes[&node];
        let (modes, style) = match data.parent {
            None => {
                let modes = [Mode::Tight; 2];
                (modes, data.spec.style(modes, data.wants, None))
            }
            Some(p) => {
                let parent = &self.nodes[&p];
                let Some(parent_modes) = parent.modes else {
                    return;
                };
                let modes = parent.spec.child_modes(parent_modes, &data.spec);
                (
                    modes,
                    data.spec.style(modes, data.wants, Some(&parent.spec)),
                )
            }
        };
        let data = self.nodes.get_mut(&node).expect("node");
        let modes_changed = data.modes != Some(modes);
        data.modes = Some(modes);
        if data.style != style {
            self.taffy
                .set_style(data.taffy, style.clone())
                .expect("taffy set_style");
            data.style = style;
            self.layout_dirty = true;
        }
        if modes_changed && data.spec.kind == LayoutKind::Builder {
            // Loose or tight, it has the same style: only what it reports
            // to its builder changes.
            self.layout_dirty = true;
        }
        let children = data.children.clone();
        for c in children {
            if force_children || modes_changed || self.nodes[&c].modes.is_none() {
                self.restyle(c, false);
            }
        }
    }

    /// Lays out the tree if anything changed and sends the frames that
    /// differ from the last ones sent.
    fn layout(&mut self, b: &mut dyn Backend) {
        if !self.layout_dirty {
            self.pending_texts.clear();
            return;
        }
        self.layout_dirty = false;
        let Some(root) = self.root_node else {
            self.pending_texts.clear();
            return;
        };
        let started = crate::stats::start();
        crate::stats::count!(LAYOUTS);
        prefetch_texts(b, &mut self.text_cache, &self.taffy, &self.pending_texts);
        self.pending_texts.clear();
        let root_taffy = self.nodes[&root].taffy;
        let available = taffy::Size {
            width: AvailableSpace::Definite(self.window.size.width),
            height: AvailableSpace::Definite(self.window.size.height),
        };
        let cache = &mut self.text_cache;
        self.taffy
            .compute_layout_with_measure(root_taffy, available, |inputs, _, ctx, style| {
                taffy::compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known, available| measure(b, cache, ctx.as_deref(), known, available),
                )
            })
            .expect("taffy layout");

        let mut frames = Vec::new();
        self.collect_frames(root, (0.0, 0.0), &mut frames, b);
        if !frames.is_empty() {
            b.set_frames(&frames);
        }
        for (node, size) in std::mem::take(&mut self.pending_content) {
            b.set_content_size(node, size);
        }
        crate::stats::time!(LAYOUT_NS, started);
    }

    /// Frames of native views relative to their native parent: offsets of
    /// layout-only nodes in between are added up.
    fn collect_frames(
        &mut self,
        node: NodeId,
        origin: (f32, f32),
        out: &mut Vec<(NodeId, Rect)>,
        b: &mut dyn Backend,
    ) {
        let is_root = Some(node) == self.root_node;
        let data = self.nodes.get_mut(&node).expect("node");
        let layout = self.taffy.layout(data.taffy).expect("taffy layout");
        let (x, y) = (origin.0 + layout.location.x, origin.1 + layout.location.y);
        let frame = Rect::new(x, y, layout.size.width, layout.size.height);
        let child_origin = if data.native { (0.0, 0.0) } else { (x, y) };
        if data.native && !is_root && data.frame != Some(frame) {
            data.frame = Some(frame);
            out.push((node, frame));
        }
        if self.handlers.contains_key(&(node, EventKind::Layout)) {
            let size = Size::new(layout.size.width, layout.size.height);
            let event = match (&data.spec.kind, data.modes) {
                (LayoutKind::Builder, Some(modes)) => {
                    Event::Constraints(builder_constraints(modes, size))
                }
                _ => Event::Layout(Rect::new(
                    layout.location.x,
                    layout.location.y,
                    size.width,
                    size.height,
                )),
            };
            let fresh = self.fresh_layout.remove(&node);
            if fresh || self.reported_layout.get(&node) != Some(&event) {
                self.reported_layout.insert(node, event.clone());
                self.pending_layout.push((node, event));
            }
        }
        if let LayoutKind::Scroll { .. } = self.nodes[&node].spec.kind {
            // The content's extent: the children's far edges plus padding.
            let data = &self.nodes[&node];
            let pad = data.spec.padding;
            let mut size = Size::new(pad.left + pad.right, pad.top + pad.bottom);
            for c in &data.children {
                let l = self
                    .taffy
                    .layout(self.nodes[c].taffy)
                    .expect("taffy layout");
                size.width = size.width.max(l.location.x + l.size.width + pad.right);
                size.height = size.height.max(l.location.y + l.size.height + pad.bottom);
            }
            if self.content_sizes.get(&node) != Some(&size) {
                self.content_sizes.insert(node, size);
                self.pending_content.push((node, size));
            }
        }
        if let LayoutKind::Fitted { fit, alignment } = self.nodes[&node].spec.kind {
            self.fit_child(node, fit, alignment, b);
        }
        for i in 0..self.nodes[&node].children.len() {
            let c = self.nodes[&node].children[i];
            self.collect_frames(c, child_origin, out, b);
        }
    }

    /// Draws a `FittedBox`'s content scaled and placed to fit, from the
    /// sizes Taffy just computed. Sent only when it changes.
    fn fit_child(&mut self, node: NodeId, fit: BoxFit, alignment: Alignment, b: &mut dyn Backend) {
        let Some(&content) = self.nodes[&node].children.first() else {
            return;
        };
        let size = |n: NodeId| {
            let l = self
                .taffy
                .layout(self.nodes[&n].taffy)
                .expect("taffy layout");
            (l.size, l.location)
        };
        let (outer, _) = size(node);
        let (inner, at) = size(content);
        let transform = fitted_transform(
            fit,
            alignment,
            Size::new(outer.width, outer.height),
            Rect::new(at.x, at.y, inner.width, inner.height),
        );
        let data = self.nodes.get_mut(&content).expect("node");
        if data.fitted.unwrap_or(ViewTransform::IDENTITY) != transform {
            data.fitted = Some(transform);
            b.set_style_prop(content, &StyleProp::Transform(transform));
        }
    }

    // -----------------------------------------------------------------------
    // Create

    /// Creates the native nodes for `node` (detached) and returns its
    /// top-level native nodes.
    fn create(
        &mut self,
        b: &mut dyn Backend,
        node: &Widget,
        scope: ScopeId,
        parent: NodeId,
    ) -> Vec<NodeId> {
        match node {
            Widget::Empty => Vec::new(),
            Widget::Element(e) => vec![self.create_element(b, e, scope)],
            Widget::Fragment(f) => f
                .children
                .iter()
                .flat_map(|c| self.create(b, c, scope, parent))
                .collect(),
            Widget::Component(c) => self.create_component(b, c, scope, parent),
        }
    }

    fn create_element(&mut self, b: &mut dyn Backend, e: &VElement, scope: ScopeId) -> NodeId {
        let id = self.alloc_node();
        e.id.set(Some(id));
        let native = needs_view(e);
        if let Some(kind) = e.kind.filter(|_| native) {
            b.create_node(id, kind);
            crate::stats::count!(VIEWS_CREATED);
            self.native_children.insert(id, Vec::new());
            if kind == NodeKind::Screen {
                // Its insets are known once it is inserted (at commit).
                self.screens.insert(id, EdgeInsets::ZERO);
                self.insets_dirty = true;
            }
            for (name, value) in &e.props {
                b.set_prop(id, name, value);
                if let ("value", PropValue::Str(v)) = (*name, value) {
                    self.field_values.insert(id, v.clone());
                }
            }
            for prop in &e.styles {
                b.set_style_prop(id, prop);
            }
            if let Some(text) = &e.text {
                if text.is_plain() {
                    b.set_text(id, &text.text());
                } else {
                    b.set_text_layout(id, text);
                }
            }
            for (event, handler) in &e.listeners {
                self.handlers.insert((id, *event), (scope, handler.clone()));
                if *event != EventKind::Layout {
                    b.set_event_handler(id, *event, true);
                }
            }
        } else {
            if e.kind.is_some() {
                log::debug!("{id} ({}) flattened: no native view", e.tag);
            }
            // Layout-only elements: core-side handlers (`Layout`) only.
            for (event, handler) in &e.listeners {
                self.handlers.insert((id, *event), (scope, handler.clone()));
            }
        }
        if e.listeners.iter().any(|(k, _)| *k == EventKind::Layout) {
            self.fresh_layout.insert(id);
        }
        let style = taffy::Style::default();
        let taffy = match e.measure {
            Measure::None => self.taffy.new_leaf(style),
            Measure::Text => {
                let ctx = NodeCtx::Text(e.text.clone().unwrap_or_default());
                let leaf = self.taffy.new_leaf_with_context(style, ctx);
                if let Ok(leaf) = leaf {
                    self.pending_texts.push(leaf);
                }
                leaf
            }
            Measure::Native => self.taffy.new_leaf_with_context(style, NodeCtx::Native(id)),
            Measure::Intrinsic(size) => self
                .taffy
                .new_leaf_with_context(style, NodeCtx::Intrinsic(size)),
        }
        .expect("taffy");
        if let Some(attach) = &e.attach {
            attach(id);
        }
        self.nodes.insert(
            id,
            NodeData {
                parent: None,
                children: Vec::new(),
                native,
                taffy,
                spec: e.layout.clone(),
                modes: None,
                wants: [false; 2],
                style: taffy::Style::default(),
                frame: None,
                fitted: None,
            },
        );
        for child in &e.children {
            for n in self.create(b, child, scope, id) {
                self.insert(id, n, None);
            }
        }
        // New: its fill wish is computed (and its children set) at commit.
        self.dirty_children.insert(id);
        id
    }

    fn create_component(
        &mut self,
        b: &mut dyn Backend,
        c: &VComponent,
        parent_scope: ScopeId,
        parent: NodeId,
    ) -> Vec<NodeId> {
        let sid = self.new_scope(parent_scope, c.component.clone(), parent);
        c.scope.set(Some(sid));
        let rendered = self.render_scope(sid);
        let natives = self.create(b, &rendered, sid, parent);
        self.scope_mut(sid).rendered = rendered;
        natives
    }

    // -----------------------------------------------------------------------
    // Remove

    /// Detaches `node`'s top-level natives from `parent`, then destroys its
    /// whole subtree.
    fn remove(&mut self, b: &mut dyn Backend, node: &Widget, parent: NodeId) {
        let mut tops = Vec::new();
        self.top_nodes(node, &mut tops);
        for n in tops {
            self.detach(b, parent, n);
        }
        self.destroy_tree(b, node);
    }

    /// Destroys natives children-first and unmounts components
    /// children-first.
    fn destroy_tree(&mut self, b: &mut dyn Backend, node: &Widget) {
        match node {
            Widget::Empty => {}
            Widget::Element(e) => {
                for child in &e.children {
                    self.destroy_tree(b, child);
                }
                if let Some(id) = e.id.get() {
                    for (event, _) in &e.listeners {
                        self.handlers.remove(&(id, *event));
                    }
                    let native = match self.nodes.remove(&id) {
                        Some(data) => {
                            let _ = self.taffy.remove(data.taffy);
                            data.native
                        }
                        None => false,
                    };
                    self.native_text.remove(&id);
                    self.field_values.remove(&id);
                    self.reported_layout.remove(&id);
                    self.fresh_layout.remove(&id);
                    self.content_sizes.remove(&id);
                    let screen = self.screens.remove(&id).is_some();
                    if screen {
                        crate::navigation::screen_destroyed(id);
                    }
                    if native && (screen || e.measure == Measure::Native) {
                        b.forget_measure(id, true);
                    }
                    if native {
                        self.native_children.remove(&id);
                        b.destroy_node(id);
                        crate::stats::count!(VIEWS_DESTROYED);
                    }
                }
            }
            Widget::Fragment(f) => {
                for child in &f.children {
                    self.destroy_tree(b, child);
                }
            }
            Widget::Component(c) => {
                if let Some(sid) = c.scope.get() {
                    if let Some(scope) = self.scopes.get_mut(sid.0) {
                        let rendered = std::mem::take(&mut scope.rendered);
                        self.destroy_tree(b, &rendered);
                    }
                    self.unmount_scope(sid);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Diff

    /// Patches `old` (currently mounted) into `new`. `after` is the native
    /// node following `old` in `parent` (`None`: end).
    fn diff(
        &mut self,
        b: &mut dyn Backend,
        old: &Widget,
        new: &Widget,
        scope: ScopeId,
        parent: NodeId,
        after: Option<NodeId>,
    ) {
        match (old, new) {
            (Widget::Empty, Widget::Empty) => {}
            (Widget::Element(o), Widget::Element(n)) if o.tag == n.tag && o.key == n.key => {
                self.diff_element(b, o, n, scope);
            }
            (Widget::Fragment(o), Widget::Fragment(n)) if o.key == n.key => {
                self.diff_children(b, &o.children, &n.children, scope, parent, after);
            }
            (Widget::Component(o), Widget::Component(n))
                if o.key == n.key && o.component.fn_id() == n.component.fn_id() =>
            {
                self.diff_component(b, o, n, after);
            }
            _ => self.replace(b, old, new, scope, parent, after),
        }
    }

    fn replace(
        &mut self,
        b: &mut dyn Backend,
        old: &Widget,
        new: &Widget,
        scope: ScopeId,
        parent: NodeId,
        after: Option<NodeId>,
    ) {
        let before = self.first_node(old).or(after);
        for n in self.create(b, new, scope, parent) {
            self.insert(parent, n, before);
        }
        self.remove(b, old, parent);
    }

    fn diff_element(&mut self, b: &mut dyn Backend, o: &VElement, n: &VElement, scope: ScopeId) {
        let id = o.id.get().expect("old element is not mounted");
        n.id.set(Some(id));

        if let Some(attach) = &n.attach {
            attach(id);
        }
        // A flattened node that now needs a view gets one below (with all
        // of `n` applied), and one that no longer needs its view loses it:
        // only a node keeping its view is patched.
        let had_view = self.nodes.get(&id).is_some_and(|d| d.native);
        let needs = needs_view(n);
        let patch = had_view && needs;
        let mut remeasure = false;
        let native_text = self.native_text.remove(&id);
        for (name, value) in &n.props {
            let unchanged = match (&native_text, *name, value) {
                // A text field's value: compare with what it shows (its
                // last report), so typing is never echoed back, and a value
                // the app rejected or changed is sent.
                (Some(shown), "value", PropValue::Str(v)) => shown == v,
                _ => o.props.iter().any(|(k, v)| k == name && v == value),
            };
            if !unchanged {
                if patch {
                    b.set_prop(id, name, value);
                }
                remeasure = true;
            }
            if let ("value", PropValue::Str(v)) = (*name, value) {
                self.field_values.insert(id, v.clone());
            }
        }
        if !n.props.iter().any(|(k, _)| *k == "value") {
            self.field_values.remove(&id);
        }
        for (name, _) in &o.props {
            if !n.props.iter().any(|(k, _)| k == name) {
                if patch {
                    b.set_prop(id, name, &PropValue::Unset);
                }
                remeasure = true;
            }
        }
        // Resets first: a new prop may replace what a removed one drew
        // (a decoration replacing a background color).
        if patch {
            for prop in &o.styles {
                if !n.styles.iter().any(|p| p.slot() == prop.slot()) {
                    b.set_style_prop(id, &prop.reset());
                }
            }
            for prop in &n.styles {
                if !o.styles.contains(prop) {
                    b.set_style_prop(id, prop);
                }
            }
        }

        if o.text != n.text {
            let was_plain = o.text.as_ref().is_none_or(TextLayout::is_plain);
            match &n.text {
                Some(t) if !(was_plain && t.is_plain()) => b.set_text_layout(id, t),
                t => b.set_text(id, &t.as_ref().map(TextLayout::text).unwrap_or_default()),
            }
            remeasure = true;
        }
        if remeasure
            && matches!(
                n.kind,
                Some(NodeKind::Screen | NodeKind::Navigator | NodeKind::Tabs)
            )
        {
            // A header shown or hidden, a screen made modal: bars move.
            self.insets_dirty = true;
            for &screen in self.screens.keys() {
                b.forget_measure(screen, false);
            }
        }
        if remeasure && n.measure == Measure::Native {
            b.forget_measure(id, false);
        }
        if let Some(data) = self.nodes.get_mut(&id) {
            if o.layout != n.layout {
                data.spec = n.layout.clone();
                if let Some(insets) = self.screens.get(&id) {
                    data.spec.padding = *insets;
                }
                self.dirty_spec.insert(id);
            }
            if let Measure::Intrinsic(size) = n.measure {
                if o.measure != n.measure {
                    let ctx = NodeCtx::Intrinsic(size);
                    let _ = self.taffy.set_node_context(data.taffy, Some(ctx));
                    let _ = self.taffy.mark_dirty(data.taffy);
                    self.layout_dirty = true;
                }
            } else if remeasure && n.measure != Measure::None {
                if n.measure == Measure::Text {
                    let ctx = NodeCtx::Text(n.text.clone().unwrap_or_default());
                    let _ = self.taffy.set_node_context(data.taffy, Some(ctx));
                    self.pending_texts.push(data.taffy);
                }
                let _ = self.taffy.mark_dirty(data.taffy);
                self.layout_dirty = true;
            }
        }

        // Handlers are swapped in the routing table; the native side only
        // hears about events being added or removed.
        let native = patch;
        for (event, handler) in &n.listeners {
            self.handlers.insert((id, *event), (scope, handler.clone()));
            if *event == EventKind::Layout {
                // A new handler (maybe for another item, in a recycled
                // list row) hears the current frame too.
                self.fresh_layout.insert(id);
                self.layout_dirty = true;
            }
            let reported = native && *event != EventKind::Layout;
            if reported && !o.listeners.iter().any(|(e, _)| e == event) {
                b.set_event_handler(id, *event, true);
            }
        }
        for (event, _) in &o.listeners {
            if !n.listeners.iter().any(|(e, _)| e == event) {
                self.handlers.remove(&(id, *event));
                if native && *event != EventKind::Layout {
                    b.set_event_handler(id, *event, false);
                }
            }
        }

        match (had_view, needs) {
            (false, true) => self.promote(b, id, n),
            (true, false) => self.demote(b, id, n),
            _ => {}
        }

        self.diff_children(b, &o.children, &n.children, scope, id, None);
    }

    /// Gives flattened node `id` a native view with everything `e` sets.
    /// Its native descendants leave the ancestor's view now and enter its
    /// own at commit.
    fn promote(&mut self, b: &mut dyn Backend, id: NodeId, e: &VElement) {
        let Some(kind) = e.kind else {
            return;
        };
        log::debug!("{id} ({}) needs a native view: created", e.tag);
        let mut moved = Vec::new();
        for &c in &self.nodes[&id].children {
            self.flatten_natives(c, &mut moved);
        }
        if let Some(container) = self.native_container(id) {
            if let Some(list) = self.native_children.get_mut(&container) {
                for v in &moved {
                    if let Some(pos) = list.iter().position(|c| c == v) {
                        list.remove(pos);
                        b.remove_child(container, *v);
                    }
                }
            }
            // It goes where its children were.
            self.dirty_native.insert(container);
        }
        b.create_node(id, kind);
        crate::stats::count!(VIEWS_CREATED);
        for (name, value) in &e.props {
            b.set_prop(id, name, value);
        }
        for prop in &e.styles {
            b.set_style_prop(id, prop);
        }
        for (event, _) in &e.listeners {
            if *event != EventKind::Layout {
                b.set_event_handler(id, *event, true);
            }
        }
        self.native_children.insert(id, Vec::new());
        self.dirty_native.insert(id);
        self.set_native(id, true, &moved);
    }

    /// Takes node `id`'s native view away: its native children move up to
    /// the nearest native ancestor (at commit), and the view is destroyed.
    fn demote(&mut self, b: &mut dyn Backend, id: NodeId, e: &VElement) {
        log::debug!("{id} ({}) no longer needs a native view: flattened", e.tag);
        let moved = self.native_children.remove(&id).unwrap_or_default();
        for &c in &moved {
            b.remove_child(id, c);
        }
        let parent = self.nodes.get(&id).and_then(|d| d.parent);
        if let Some(container) = parent.and_then(|p| self.native_container(p)) {
            if let Some(list) = self.native_children.get_mut(&container)
                && let Some(pos) = list.iter().position(|&c| c == id)
            {
                list.remove(pos);
                b.remove_child(container, id);
            }
            self.dirty_native.insert(container);
        }
        b.destroy_node(id);
        crate::stats::count!(VIEWS_DESTROYED);
        self.set_native(id, false, &moved);
    }

    /// Records whether `id` has a view; it and the native views that moved
    /// get their frames sent again, relative to their new parents.
    fn set_native(&mut self, id: NodeId, native: bool, moved: &[NodeId]) {
        if let Some(data) = self.nodes.get_mut(&id) {
            data.native = native;
            data.frame = None;
        }
        for v in moved {
            if let Some(data) = self.nodes.get_mut(v) {
                data.frame = None;
            }
        }
        self.layout_dirty = true;
    }

    fn diff_component(
        &mut self,
        b: &mut dyn Backend,
        o: &VComponent,
        n: &VComponent,
        after: Option<NodeId>,
    ) {
        let sid = o.scope.get().expect("old component is not mounted");
        n.scope.set(Some(sid));
        if !o.component.props_eq(&*n.component) {
            self.scope_mut(sid).component = n.component.clone();
            self.rerender(b, sid, after);
        }
    }

    fn diff_children(
        &mut self,
        b: &mut dyn Backend,
        old: &[Widget],
        new: &[Widget],
        scope: ScopeId,
        parent: NodeId,
        after: Option<NodeId>,
    ) {
        if keyed(old) && keyed(new) {
            self.diff_keyed(b, old, new, scope, parent, after);
        } else {
            self.diff_unkeyed(b, old, new, scope, parent, after);
        }
    }

    /// Children without keys: the common prefix and suffix of children of
    /// the same kind are patched in place, then the rest is matched by
    /// position. Inserting or removing a child leaves the ones after it
    /// alone (lists of the same length are matched by position, as before).
    fn diff_unkeyed(
        &mut self,
        b: &mut dyn Backend,
        old: &[Widget],
        new: &[Widget],
        scope: ScopeId,
        parent: NodeId,
        after: Option<NodeId>,
    ) {
        let mut start = 0;
        let (mut old_end, mut new_end) = (old.len(), new.len());
        while start < old_end && start < new_end && same_kind(&old[start], &new[start]) {
            let anchor = self.first_node_in(&old[start + 1..]).or(after);
            self.diff(b, &old[start], &new[start], scope, parent, anchor);
            start += 1;
        }
        while old_end > start && new_end > start && same_kind(&old[old_end - 1], &new[new_end - 1])
        {
            let anchor = self.first_node_in(&new[new_end..]).or(after);
            self.diff(
                b,
                &old[old_end - 1],
                &new[new_end - 1],
                scope,
                parent,
                anchor,
            );
            old_end -= 1;
            new_end -= 1;
        }

        // Native node after the middle section.
        let tail_anchor = self.first_node_in(&new[new_end..]).or(after);
        let common = (old_end - start).min(new_end - start);
        for k in 0..common {
            let i = start + k;
            let anchor = self.first_node_in(&old[i + 1..old_end]).or(tail_anchor);
            self.diff(b, &old[i], &new[i], scope, parent, anchor);
        }
        for o in &old[start + common..old_end] {
            self.remove(b, o, parent);
        }
        for n in &new[start + common..new_end] {
            for native in self.create(b, n, scope, parent) {
                self.insert(parent, native, tail_anchor);
            }
        }
    }

    /// Keyed children: patch the common prefix and suffix, then match the
    /// middle by key, keep the longest increasing subsequence of old
    /// positions in place and move only the rest.
    fn diff_keyed(
        &mut self,
        b: &mut dyn Backend,
        old: &[Widget],
        new: &[Widget],
        scope: ScopeId,
        parent: NodeId,
        after: Option<NodeId>,
    ) {
        let mut start = 0;
        let (mut old_end, mut new_end) = (old.len(), new.len());

        while start < old_end && start < new_end && old[start].key() == new[start].key() {
            let anchor = self.first_node_in(&old[start + 1..]).or(after);
            self.diff(b, &old[start], &new[start], scope, parent, anchor);
            start += 1;
        }
        while old_end > start && new_end > start && old[old_end - 1].key() == new[new_end - 1].key()
        {
            let anchor = self.first_node_in(&new[new_end..]).or(after);
            self.diff(
                b,
                &old[old_end - 1],
                &new[new_end - 1],
                scope,
                parent,
                anchor,
            );
            old_end -= 1;
            new_end -= 1;
        }

        // Native node after the middle section.
        let tail_anchor = self.first_node_in(&new[new_end..]).or(after);

        if start == old_end {
            for n in &new[start..new_end] {
                for native in self.create(b, n, scope, parent) {
                    self.insert(parent, native, tail_anchor);
                }
            }
            return;
        }
        if start == new_end {
            for o in &old[start..old_end] {
                self.remove(b, o, parent);
            }
            return;
        }

        let new_index: HashMap<&str, usize> = (start..new_end)
            .map(|j| (new[j].key().expect("keyed"), j))
            .collect();
        const NEW: usize = usize::MAX;
        let mut source = vec![NEW; new_end - start];
        for i in start..old_end {
            match new_index.get(old[i].key().expect("keyed")) {
                Some(&j) => {
                    source[j - start] = i;
                    let anchor = self.first_node_in(&old[i + 1..old_end]).or(tail_anchor);
                    self.diff(b, &old[i], &new[j], scope, parent, anchor);
                }
                None => self.remove(b, &old[i], parent),
            }
        }

        let stay = longest_increasing_subsequence(&source, NEW);
        let mut anchor = tail_anchor;
        for j in (start..new_end).rev() {
            let rel = j - start;
            if source[rel] == NEW {
                for native in self.create(b, &new[j], scope, parent) {
                    self.insert(parent, native, anchor);
                }
            } else if !stay.contains(&rel) {
                let mut natives = Vec::new();
                self.top_nodes(&new[j], &mut natives);
                for native in natives {
                    self.insert(parent, native, anchor);
                }
            }
            anchor = self.first_node(&new[j]).or(anchor);
        }
    }
}

/// Whether `diff` patches `old` into `new` (rather than replacing it).
fn same_kind(old: &Widget, new: &Widget) -> bool {
    match (old, new) {
        (Widget::Empty, Widget::Empty) => true,
        (Widget::Element(o), Widget::Element(n)) => o.tag == n.tag && o.key == n.key,
        (Widget::Fragment(o), Widget::Fragment(n)) => o.key == n.key,
        (Widget::Component(o), Widget::Component(n)) => {
            o.key == n.key && o.component.fn_id() == n.component.fn_id()
        }
        _ => false,
    }
}

impl Drop for VirtualDom {
    fn drop(&mut self) {
        // Drop the scopes (and the closures they hold) before resetting the
        // runtime, which runs any remaining effect cleanups.
        drop(std::mem::take(&mut self.scopes));
        hooks::reset_contexts();
        hooks::set_window_signal(None);
        crate::color_scheme::set_signal(None);
        crate::text_scale::set_signal(None);
        crate::keyboard::set_signal(None);
        crate::task::reset();
        crate::lifecycle::reset();
        reactive::reset();
        let _ = ACTIVE.try_with(|a| a.set(false));
    }
}

/// Inserts (or moves) native view `child` into `parent` before `before`,
/// keeping the mirror `list` of `parent`'s children in sync.
/// Whether `e` gets a native view: every element of a native kind does,
/// except a plain view that paints, clips and hears nothing while view
/// flattening is on ([`crate::debug::set_view_flattening`]).
fn needs_view(e: &VElement) -> bool {
    match e.kind {
        None => false,
        Some(NodeKind::View) => !crate::debug::view_flattening() || !flattenable(e),
        Some(_) => true,
    }
}

/// A view that would paint, clip and hear nothing: no props, no native
/// listeners (`Layout` is the core's), no platform hook, and only styles
/// at their native defaults.
fn flattenable(e: &VElement) -> bool {
    e.attach.is_none()
        && e.props.is_empty()
        && e.text.is_none()
        && e.listeners.iter().all(|(k, _)| *k == EventKind::Layout)
        && e.styles.iter().all(|s| match s {
            StyleProp::Background(c) => c.0 >> 24 == 0,
            StyleProp::Opacity(o) => *o >= 1.0,
            StyleProp::Clip(r) => r.is_none(),
            StyleProp::Decoration(d) => d.is_empty(),
            StyleProp::Transform(t) => t.is_identity(),
            StyleProp::ZIndex(z) => *z == 0,
            StyleProp::ClipShape(s) => s.is_none(),
            StyleProp::ShaderMask(g) => g.is_none(),
            StyleProp::ColorFilter(f) => f.is_none(),
        })
}

fn native_insert(
    b: &mut dyn Backend,
    list: &mut Vec<NodeId>,
    parent: NodeId,
    child: NodeId,
    before: Option<NodeId>,
) {
    if let Some(pos) = list.iter().position(|&c| c == child) {
        list.remove(pos);
    }
    let index = match before {
        Some(anchor) => list
            .iter()
            .position(|&c| c == anchor)
            .expect("anchor is not a child of parent"),
        None => list.len(),
    };
    list.insert(index, child);
    b.insert_child(parent, child, index);
}

/// Measures a Taffy leaf: text through the cache, native controls through
/// the backend.
fn measure(
    b: &mut dyn Backend,
    cache: &mut TextCache,
    ctx: Option<&NodeCtx>,
    known: taffy::Size<Option<f32>>,
    available: taffy::Size<AvailableSpace>,
) -> taffy::Size<f32> {
    if let (Some(width), Some(height)) = (known.width, known.height) {
        return taffy::Size { width, height };
    }
    let max_width = known.width.or(match available.width {
        AvailableSpace::Definite(w) => Some(w),
        AvailableSpace::MinContent => Some(0.0),
        AvailableSpace::MaxContent => None,
    });
    let size = match ctx {
        None => Size::ZERO,
        Some(NodeCtx::Text(text)) => {
            let natural = measure_text(b, cache, text, None);
            match max_width {
                Some(max) if natural.width > max => {
                    if known.width.is_none() && available.width == AvailableSpace::MinContent {
                        // Min-content: the widest word.
                        measure_text(b, cache, text, Some(max))
                    } else if !text.soft_wrap {
                        Size::new(max, natural.height)
                    } else {
                        let wrapped = measure_text(b, cache, text, Some(max));
                        match text.width_basis {
                            TextWidthBasis::Parent => Size::new(max, wrapped.height),
                            TextWidthBasis::LongestLine => wrapped,
                        }
                    }
                }
                _ => natural,
            }
        }
        Some(NodeCtx::Native(node)) => {
            crate::stats::count!(MEASURES);
            b.measure_node(*node, max_width)
        }
        Some(NodeCtx::Intrinsic(natural)) if natural.width <= 0.0 || natural.height <= 0.0 => {
            // Not loaded yet: only the sizes it was given.
            Size::new(known.width.unwrap_or(0.0), known.height.unwrap_or(0.0))
        }
        Some(NodeCtx::Intrinsic(natural)) => {
            // Scaled down (never up) to fit, keeping the aspect ratio; a
            // known side sets the other.
            let ratio = if natural.height > 0.0 {
                natural.width / natural.height
            } else {
                1.0
            };
            match (known.width, known.height) {
                (Some(w), None) => Size::new(w, if ratio > 0.0 { w / ratio } else { 0.0 }),
                (None, Some(h)) => Size::new(h * ratio, h),
                _ => {
                    let max_h = match available.height {
                        AvailableSpace::Definite(h) => h,
                        _ => f32::INFINITY,
                    };
                    let scale = 1f32
                        .min(max_width.unwrap_or(f32::INFINITY) / natural.width.max(f32::EPSILON))
                        .min(max_h / natural.height.max(f32::EPSILON));
                    Size::new(natural.width * scale, natural.height * scale)
                }
            }
        }
    };
    taffy::Size {
        width: known.width.unwrap_or(size.width),
        height: known.height.unwrap_or(size.height),
    }
}

/// Text sizes by layout and width bucket (`None`: no width limit), looked
/// up without cloning the layout.
#[derive(Default)]
struct TextCache {
    sizes: HashMap<TextLayout, TextSizes>,
    /// Sizes held, over every layout.
    len: usize,
}

impl TextCache {
    fn get(&self, text: &TextLayout, bucket: Option<u32>) -> Option<Size> {
        let sizes = self.sizes.get(text)?;
        if sizes.first.0 == bucket {
            return Some(sizes.first.1);
        }
        sizes
            .more
            .iter()
            .find(|(b, _)| *b == bucket)
            .map(|&(_, size)| size)
    }

    /// Adds a size not cached yet; past [`TEXT_CACHE_LIMIT`] sizes the
    /// cache starts over.
    fn insert(&mut self, text: &TextLayout, bucket: Option<u32>, size: Size) {
        if self.len >= TEXT_CACHE_LIMIT {
            self.clear();
        }
        match self.sizes.get_mut(text) {
            Some(sizes) => sizes.more.push((bucket, size)),
            None => {
                let sizes = TextSizes {
                    first: (bucket, size),
                    more: Vec::new(),
                };
                self.sizes.insert(text.clone(), sizes);
            }
        }
        self.len += 1;
    }

    fn clear(&mut self) {
        self.sizes.clear();
        self.len = 0;
    }
}

/// The sizes of one text by width bucket; most texts have one, which
/// needs no allocation.
struct TextSizes {
    first: (Option<u32>, Size),
    more: Vec<(Option<u32>, Size)>,
}

/// Measures the natural size (the first thing layout asks) of the texts of
/// `leaves` not cached yet, with one backend call.
fn prefetch_texts(
    b: &mut dyn Backend,
    cache: &mut TextCache,
    taffy: &TaffyTree<NodeCtx>,
    leaves: &[taffy::NodeId],
) {
    if leaves.len() < 2 {
        // Layout measures it, if anything, with the same one call.
        return;
    }
    let mut seen = HashSet::new();
    // A leaf removed since is skipped (or, if Taffy reused its id, measured
    // a little early).
    let texts: Vec<&TextLayout> = leaves
        .iter()
        .filter_map(|&leaf| match taffy.get_node_context(leaf) {
            Some(NodeCtx::Text(text)) => Some(text),
            _ => None,
        })
        .filter(|text| cache.get(text, None).is_none() && seen.insert(*text))
        .collect();
    if texts.len() < 2 {
        return;
    }
    if cache.len + texts.len() > TEXT_CACHE_LIMIT {
        cache.clear();
    }
    let request: Vec<_> = texts.iter().map(|&text| (text, None)).collect();
    let sizes = b.measure_texts(&request);
    for (text, size) in texts.into_iter().zip(sizes) {
        crate::stats::count!(MEASURES);
        cache.insert(text, None, size);
    }
}

/// `text` measured by the backend at most `max_width` wide, cached.
fn measure_text(
    b: &mut dyn Backend,
    cache: &mut TextCache,
    text: &TextLayout,
    max_width: Option<f32>,
) -> Size {
    // Half-pixel buckets: re-measuring for a width that differs by less is
    // pointless.
    let bucket = max_width.map(|w| (w.max(0.0) * 2.0).round() as u32);
    if let Some(size) = cache.get(text, bucket) {
        return size;
    }
    crate::stats::count!(MEASURES);
    let size = b.measure_text(text, max_width);
    cache.insert(text, bucket, size);
    size
}

/// True if every node has a key and the keys are unique. Duplicate keys log
/// a warning and fall back to positional diffing.
fn keyed(nodes: &[Widget]) -> bool {
    if nodes.is_empty() || nodes.iter().any(|n| n.key().is_none()) {
        return false;
    }
    let mut seen = HashSet::new();
    for n in nodes {
        if !seen.insert(n.key()) {
            log::warn!("duplicate key {:?} in list; diffing by position", n.key());
            return false;
        }
    }
    true
}

/// Positions (indices into `seq`) of a longest strictly increasing
/// subsequence, ignoring entries equal to `skip`. O(n log n).
fn longest_increasing_subsequence(seq: &[usize], skip: usize) -> HashSet<usize> {
    let mut tails: Vec<usize> = Vec::new(); // positions
    let mut prev = vec![usize::MAX; seq.len()];
    for (i, &v) in seq.iter().enumerate() {
        if v == skip {
            continue;
        }
        let at = tails.partition_point(|&t| seq[t] < v);
        if at > 0 {
            prev[i] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut out = HashSet::new();
    let mut cur = tails.last().copied();
    while let Some(i) = cur {
        out.insert(i);
        cur = (prev[i] != usize::MAX).then_some(prev[i]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lis() {
        let s = |v: &[usize]| {
            let mut r: Vec<_> = longest_increasing_subsequence(v, usize::MAX)
                .into_iter()
                .collect();
            r.sort();
            r
        };
        assert_eq!(s(&[3, 0, 1, 2]), vec![1, 2, 3]);
        assert_eq!(s(&[0, 1, 2]), vec![0, 1, 2]);
        assert_eq!(s(&[2, 1, 0]).len(), 1);
        assert_eq!(s(&[usize::MAX, 1, usize::MAX, 2]), vec![1, 3]);
    }
}
