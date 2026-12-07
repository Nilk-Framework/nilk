//! The virtual DOM: owns component scopes, diffs renders and emits
//! [`Backend`] operations.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::arena::Arena;
use crate::backend::{Backend, EventKind, NodeId, NodeKind, PropValue};
use crate::hooks::{self, HookSlot};
use crate::reactive::{self, ObserverKey, ScopeId};
use crate::widget::{AnyComponent, Event, Handler, VComponent, VElement, Widget, component};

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
    native_parent: NodeId,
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
    handlers: HashMap<(NodeId, EventKind), Handler>,
    /// Mirror of each native node's children, in order.
    children: HashMap<NodeId, Vec<NodeId>>,
    flush_requested: bool,
    /// Scopes already re-rendered in the current flush round.
    rendered_this_round: HashSet<ScopeId>,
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
        ACTIVE.with(|active| {
            assert!(
                !active.replace(true),
                "only one VirtualDom may exist per thread at a time"
            );
        });
        let mut scopes = Arena::default();
        let root_scope = ScopeId(scopes.insert_with(|key| Scope {
            parent: None,
            depth: 0,
            component: root_component.component,
            hooks: Vec::new(),
            observer: reactive::create_scope_observer(ScopeId(key)),
            rendered: Widget::Empty,
            native_parent: NodeId(0),
        }));
        VirtualDom {
            scopes,
            root_scope,
            root_node: None,
            next_node: 0,
            handlers: HashMap::new(),
            children: HashMap::new(),
            flush_requested: false,
            rendered_this_round: HashSet::new(),
        }
    }

    /// Renders the app for the first time and mounts it, then runs effects.
    pub fn rebuild(&mut self, b: &mut dyn Backend) {
        assert!(self.root_node.is_none(), "rebuild called twice");
        let root = self.alloc_node();
        b.create_node(root, NodeKind::Column);
        self.children.insert(root, Vec::new());
        self.root_node = Some(root);

        let sid = self.root_scope;
        self.scope_mut(sid).native_parent = root;
        let rendered = self.render_scope(sid);
        let natives = self.create(b, &rendered, sid, root);
        self.scope_mut(sid).rendered = rendered;
        for n in natives {
            self.insert(b, root, n, None);
        }
        b.mount_root(root);
        self.flush(b);
    }

    /// Routes a native event to its handler, then asks the platform for a
    /// flush if the handler changed any state. Returns whether a handler
    /// was found.
    pub fn handle_event(&mut self, b: &mut dyn Backend, node: NodeId, event: Event) -> bool {
        let Some(handler) = self.handlers.get(&(node, event.kind())).cloned() else {
            log::warn!("{:?} on {node} has no handler", event.kind());
            return false;
        };
        reactive::untrack(|| (handler.borrow_mut())(&event));
        self.schedule(b);
        true
    }

    /// Calls `request_flush` once if there is pending work and no flush is
    /// already requested. Call it after changing signals outside an event.
    pub fn schedule(&mut self, b: &mut dyn Backend) {
        // Recompute stale memos now: if none of them changed value, there
        // may be nothing to flush at all.
        reactive::process_memos();
        if !self.flush_requested && reactive::has_pending_work() {
            self.flush_requested = true;
            b.request_flush();
        }
    }

    /// Applies all pending updates: recomputes memos, re-renders dirty
    /// components (parents first), patches the native tree, then runs
    /// effects. Repeats while effects cause more updates.
    pub fn flush(&mut self, b: &mut dyn Backend) {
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
            reactive::run_effects();
            if !reactive::has_pending_work() {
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
        self.children.clear();
        self.handlers.clear();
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
        native_parent: NodeId,
    ) -> ScopeId {
        let depth = self.scope(parent).depth + 1;
        ScopeId(self.scopes.insert_with(|key| Scope {
            parent: Some(parent),
            depth,
            component,
            hooks: Vec::new(),
            observer: reactive::create_scope_observer(ScopeId(key)),
            rendered: Widget::Empty,
            native_parent,
        }))
    }

    fn render_scope(&mut self, sid: ScopeId) -> Widget {
        let scope = self.scope_mut(sid);
        let component = scope.component.clone();
        let observer = scope.observer;
        let hooks = std::mem::take(&mut scope.hooks);
        // A scope with no hook slots (first render, or after a panic lost
        // them) initialises its hooks from scratch.
        let first_render = hooks.is_empty();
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
        let parent = self.scope(sid).native_parent;
        self.diff(b, &old, &new, sid, parent, after);
        self.scope_mut(sid).rendered = new;
    }

    fn unmount_scope(&mut self, sid: ScopeId) {
        if let Some(scope) = self.scopes.remove(sid.0) {
            reactive::dispose_scope(sid, scope.observer);
        }
    }

    // -----------------------------------------------------------------------
    // Native tree helpers

    fn alloc_node(&mut self) -> NodeId {
        self.next_node += 1;
        NodeId(self.next_node)
    }

    /// Inserts (or moves) `child` into `parent` before `before` (`None`:
    /// append), keeping the mirror in sync. Skips no-op moves.
    fn insert(
        &mut self,
        b: &mut dyn Backend,
        parent: NodeId,
        child: NodeId,
        before: Option<NodeId>,
    ) {
        if before == Some(child) {
            return;
        }
        let list = self.children.get_mut(&parent).expect("unknown parent");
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
        b.insert_child(parent, child, index);
    }

    fn detach(&mut self, b: &mut dyn Backend, parent: NodeId, child: NodeId) {
        if let Some(list) = self.children.get_mut(&parent) {
            list.retain(|&c| c != child);
        }
        b.remove_child(parent, child);
    }

    fn first_native(&self, node: &Widget) -> Option<NodeId> {
        match node {
            Widget::Empty => None,
            Widget::Element(e) => e.native.get(),
            Widget::Fragment(f) => self.first_native_in(&f.children),
            Widget::Component(c) => c
                .scope
                .get()
                .and_then(|sid| self.scopes.get(sid.0))
                .and_then(|s| self.first_native(&s.rendered)),
        }
    }

    fn first_native_in(&self, nodes: &[Widget]) -> Option<NodeId> {
        nodes.iter().find_map(|n| self.first_native(n))
    }

    /// All top-level native nodes of `node`, in order.
    fn natives(&self, node: &Widget, out: &mut Vec<NodeId>) {
        match node {
            Widget::Empty => {}
            Widget::Element(e) => out.extend(e.native.get()),
            Widget::Fragment(f) => f.children.iter().for_each(|c| self.natives(c, out)),
            Widget::Component(c) => {
                if let Some(scope) = c.scope.get().and_then(|sid| self.scopes.get(sid.0)) {
                    self.natives(&scope.rendered, out);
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
                    return match self.first_native_in(&nodes[i + 1..]) {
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
        e.native.set(Some(id));
        b.create_node(id, e.kind);
        self.children.insert(id, Vec::new());
        for (name, value) in &e.props {
            b.set_prop(id, name, value);
        }
        if let Some(text) = &e.text {
            b.set_text(id, text);
        }
        for (event, handler) in &e.listeners {
            self.handlers.insert((id, *event), handler.clone());
            b.set_event_handler(id, *event, true);
        }
        for child in &e.children {
            for n in self.create(b, child, scope, id) {
                self.insert(b, id, n, None);
            }
        }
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
        self.natives(node, &mut tops);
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
                if let Some(id) = e.native.get() {
                    for (event, _) in &e.listeners {
                        self.handlers.remove(&(id, *event));
                    }
                    self.children.remove(&id);
                    b.destroy_node(id);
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
            (Widget::Element(o), Widget::Element(n)) if o.kind == n.kind && o.key == n.key => {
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
        let before = self.first_native(old).or(after);
        for n in self.create(b, new, scope, parent) {
            self.insert(b, parent, n, before);
        }
        self.remove(b, old, parent);
    }

    fn diff_element(&mut self, b: &mut dyn Backend, o: &VElement, n: &VElement, scope: ScopeId) {
        let id = o.native.get().expect("old element is not mounted");
        n.native.set(Some(id));

        for (name, value) in &n.props {
            let unchanged = o.props.iter().any(|(k, v)| k == name && v == value);
            if !unchanged {
                b.set_prop(id, name, value);
            }
        }
        for (name, _) in &o.props {
            if !n.props.iter().any(|(k, _)| k == name) {
                b.set_prop(id, name, &PropValue::Unset);
            }
        }

        if o.text != n.text {
            b.set_text(id, n.text.as_deref().unwrap_or(""));
        }

        // Handlers are swapped in the routing table; the native side only
        // hears about events being added or removed.
        for (event, handler) in &n.listeners {
            self.handlers.insert((id, *event), handler.clone());
            if !o.listeners.iter().any(|(e, _)| e == event) {
                b.set_event_handler(id, *event, true);
            }
        }
        for (event, _) in &o.listeners {
            if !n.listeners.iter().any(|(e, _)| e == event) {
                self.handlers.remove(&(id, *event));
                b.set_event_handler(id, *event, false);
            }
        }

        self.diff_children(b, &o.children, &n.children, scope, id, None);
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

    /// Children without keys are matched by position.
    fn diff_unkeyed(
        &mut self,
        b: &mut dyn Backend,
        old: &[Widget],
        new: &[Widget],
        scope: ScopeId,
        parent: NodeId,
        after: Option<NodeId>,
    ) {
        let common = old.len().min(new.len());
        for i in 0..common {
            let anchor = self.first_native_in(&old[i + 1..]).or(after);
            self.diff(b, &old[i], &new[i], scope, parent, anchor);
        }
        for o in &old[common..] {
            self.remove(b, o, parent);
        }
        for n in &new[common..] {
            for native in self.create(b, n, scope, parent) {
                self.insert(b, parent, native, after);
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
            let anchor = self.first_native_in(&old[start + 1..]).or(after);
            self.diff(b, &old[start], &new[start], scope, parent, anchor);
            start += 1;
        }
        while old_end > start && new_end > start && old[old_end - 1].key() == new[new_end - 1].key()
        {
            let anchor = self.first_native_in(&new[new_end..]).or(after);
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
        let tail_anchor = self.first_native_in(&new[new_end..]).or(after);

        if start == old_end {
            for n in &new[start..new_end] {
                for native in self.create(b, n, scope, parent) {
                    self.insert(b, parent, native, tail_anchor);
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
                    let anchor = self.first_native_in(&old[i + 1..old_end]).or(tail_anchor);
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
                    self.insert(b, parent, native, anchor);
                }
            } else if !stay.contains(&rel) {
                let mut natives = Vec::new();
                self.natives(&new[j], &mut natives);
                for native in natives {
                    self.insert(b, parent, native, anchor);
                }
            }
            anchor = self.first_native(&new[j]).or(anchor);
        }
    }
}

impl Drop for VirtualDom {
    fn drop(&mut self) {
        // Drop the scopes (and the closures they hold) before resetting the
        // runtime, which runs any remaining effect cleanups.
        drop(std::mem::take(&mut self.scopes));
        reactive::reset();
        let _ = ACTIVE.try_with(|a| a.set(false));
    }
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
