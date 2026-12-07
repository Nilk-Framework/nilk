//! Fine-grained reactivity: signals, memos and effects with automatic
//! dependency tracking.
//!
//! All state lives in a thread-local runtime. The rule that keeps the
//! `RefCell`s sound is: **never run user code while holding a borrow.**
//! Closures and values are cloned (`Rc`) out of the runtime, the borrow is
//! released, and only then is the user code called.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::marker::PhantomData;
use std::ops::{AddAssign, SubAssign};
use std::rc::Rc;

use crate::arena::{Arena, Key};

/// Identifies a component instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeId(pub(crate) Key);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ValueKey(Key);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ObserverKey(Key);

type Cleanup = Box<dyn FnOnce()>;
type Thunk = Rc<RefCell<dyn FnMut()>>;

const DISPOSED: &str = "signal or memo used after the component that created it was unmounted";

struct ValueSlot {
    value: Rc<RefCell<Box<dyn Any>>>,
    subscribers: BTreeSet<ObserverKey>,
}

pub(crate) enum ObserverKind {
    /// A component's render function.
    Scope(ScopeId),
    /// Recomputes a memo and notifies its subscribers if the value changed.
    Memo(Thunk),
    Effect(Thunk),
}

struct ObserverSlot {
    kind: ObserverKind,
    deps: Vec<ValueKey>,
    cleanups: Vec<Cleanup>,
    /// Memo: stale. Effect: waiting to run.
    queued: bool,
}

/// Signals and observers created while a component renders; freed when it
/// unmounts.
#[derive(Default)]
struct Owned {
    values: Vec<ValueKey>,
    observers: Vec<ObserverKey>,
}

#[derive(Default)]
struct Runtime {
    values: RefCell<Arena<ValueSlot>>,
    observers: RefCell<Arena<ObserverSlot>>,
    /// Observer currently tracking reads (`None` = untracked).
    stack: RefCell<Vec<Option<ObserverKey>>>,
    /// Scope that owns newly created signals/memos/effects.
    owners: RefCell<Vec<ScopeId>>,
    owned: RefCell<BTreeMap<ScopeId, Owned>>,
    dirty_scopes: RefCell<BTreeSet<ScopeId>>,
    stale_memos: RefCell<Vec<ObserverKey>>,
    effects: RefCell<Vec<ObserverKey>>,
}

thread_local! {
    static RT: Runtime = Runtime::default();
}

fn rt<R>(f: impl FnOnce(&Runtime) -> R) -> R {
    RT.with(f)
}

// ---------------------------------------------------------------------------
// Values and tracking

pub(crate) fn create_value(value: Box<dyn Any>) -> ValueKey {
    rt(|rt| {
        let key = ValueKey(rt.values.borrow_mut().insert(ValueSlot {
            value: Rc::new(RefCell::new(value)),
            subscribers: BTreeSet::new(),
        }));
        if let Some(&owner) = rt.owners.borrow().last() {
            rt.owned
                .borrow_mut()
                .entry(owner)
                .or_default()
                .values
                .push(key);
        }
        key
    })
}

fn value_cell(key: ValueKey) -> Rc<RefCell<Box<dyn Any>>> {
    rt(|rt| rt.values.borrow().get(key.0).map(|s| s.value.clone()))
        .unwrap_or_else(|| panic!("{DISPOSED}"))
}

/// Subscribes the currently running observer (if any) to `key`.
fn track(key: ValueKey) {
    rt(|rt| {
        let Some(observer) = rt.stack.borrow().last().copied().flatten() else {
            return;
        };
        let mut observers = rt.observers.borrow_mut();
        let Some(slot) = observers.get_mut(observer.0) else {
            return;
        };
        if !slot.deps.contains(&key) {
            slot.deps.push(key);
            if let Some(value) = rt.values.borrow_mut().get_mut(key.0) {
                value.subscribers.insert(observer);
            }
        }
    });
}

/// Marks everything that read `key` as needing work.
fn notify(key: ValueKey) {
    rt(|rt| {
        let subscribers: Vec<ObserverKey> = rt
            .values
            .borrow()
            .get(key.0)
            .map(|s| s.subscribers.iter().copied().collect())
            .unwrap_or_default();
        let mut observers = rt.observers.borrow_mut();
        for observer in subscribers {
            let Some(slot) = observers.get_mut(observer.0) else {
                continue;
            };
            match &slot.kind {
                ObserverKind::Scope(scope) => {
                    rt.dirty_scopes.borrow_mut().insert(*scope);
                }
                ObserverKind::Memo(_) if !slot.queued => {
                    slot.queued = true;
                    rt.stale_memos.borrow_mut().push(observer);
                }
                ObserverKind::Effect(_) if !slot.queued => {
                    slot.queued = true;
                    rt.effects.borrow_mut().push(observer);
                }
                _ => {}
            }
        }
    });
}

fn clear_deps(observer: ObserverKey) {
    rt(|rt| {
        let deps = rt
            .observers
            .borrow_mut()
            .get_mut(observer.0)
            .map(|o| std::mem::take(&mut o.deps))
            .unwrap_or_default();
        let mut values = rt.values.borrow_mut();
        for dep in deps {
            if let Some(value) = values.get_mut(dep.0) {
                value.subscribers.remove(&observer);
            }
        }
    });
}

/// Runs `f` with `observer` collecting the signals it reads (replacing its
/// previous dependencies). `None` runs `f` untracked.
pub(crate) fn run_tracked<R>(observer: Option<ObserverKey>, f: impl FnOnce() -> R) -> R {
    if let Some(observer) = observer {
        clear_deps(observer);
    }
    rt(|rt| rt.stack.borrow_mut().push(observer));
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            let _ = RT.try_with(|rt| rt.stack.borrow_mut().pop());
        }
    }
    let _pop = Pop;
    f()
}

/// Runs `f` without subscribing the current component/memo/effect to the
/// signals it reads.
pub fn untrack<R>(f: impl FnOnce() -> R) -> R {
    run_tracked(None, f)
}

/// Runs `f` with `scope` as the owner of any signal/memo/effect it creates.
pub(crate) fn with_owner<R>(scope: ScopeId, f: impl FnOnce() -> R) -> R {
    rt(|rt| rt.owners.borrow_mut().push(scope));
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            let _ = RT.try_with(|rt| rt.owners.borrow_mut().pop());
        }
    }
    let _pop = Pop;
    f()
}

// ---------------------------------------------------------------------------
// Observers

pub(crate) fn create_observer(kind: ObserverKind) -> ObserverKey {
    rt(|rt| {
        let owned = !matches!(kind, ObserverKind::Scope(_));
        let key = ObserverKey(rt.observers.borrow_mut().insert(ObserverSlot {
            kind,
            deps: Vec::new(),
            cleanups: Vec::new(),
            queued: false,
        }));
        if let Some(&owner) = rt.owners.borrow().last().filter(|_| owned) {
            rt.owned
                .borrow_mut()
                .entry(owner)
                .or_default()
                .observers
                .push(key);
        }
        key
    })
}

fn is_queued(observer: ObserverKey) -> bool {
    rt(|rt| {
        rt.observers
            .borrow()
            .get(observer.0)
            .is_some_and(|o| o.queued)
    })
}

/// Runs a memo or effect now: first its cleanups, then its body, tracked.
fn run_observer(observer: ObserverKey) {
    let found = rt(|rt| {
        let mut observers = rt.observers.borrow_mut();
        let slot = observers.get_mut(observer.0)?;
        slot.queued = false;
        let thunk = match &slot.kind {
            ObserverKind::Memo(f) | ObserverKind::Effect(f) => f.clone(),
            ObserverKind::Scope(_) => return None,
        };
        Some((thunk, std::mem::take(&mut slot.cleanups)))
    });
    let Some((thunk, cleanups)) = found else {
        return;
    };
    for cleanup in cleanups.into_iter().rev() {
        cleanup();
    }
    run_tracked(Some(observer), || (thunk.borrow_mut())());
}

fn dispose_observer(observer: ObserverKey) {
    clear_deps(observer);
    let slot = rt(|rt| rt.observers.borrow_mut().remove(observer.0));
    if let Some(slot) = slot {
        for cleanup in slot.cleanups.into_iter().rev() {
            cleanup();
        }
    }
}

fn dispose_value(key: ValueKey) {
    // Bind first so the value is dropped after the borrow is released.
    let slot = rt(|rt| rt.values.borrow_mut().remove(key.0));
    drop(slot);
}

/// Registers `f` to run before the current effect re-runs and when its
/// component unmounts. Call it inside a [`use_effect`](crate::use_effect)
/// body; anywhere else it logs a warning and `f` never runs.
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    let attached = rt(|rt| {
        let observer = rt.stack.borrow().last().copied().flatten()?;
        let mut observers = rt.observers.borrow_mut();
        let slot = observers.get_mut(observer.0)?;
        match slot.kind {
            ObserverKind::Effect(_) => Some(slot),
            _ => None,
        }
        .map(|slot| slot.cleanups.push(Box::new(f)))
    });
    if attached.is_none() {
        log::warn!("on_cleanup called outside an effect; it will never run");
    }
}

// ---------------------------------------------------------------------------
// Scheduler interface (used by VirtualDom)

pub(crate) fn create_scope_observer(scope: ScopeId) -> ObserverKey {
    create_observer(ObserverKind::Scope(scope))
}

/// Frees everything a scope owns: its memos and effects (running effect
/// cleanups), its signals, and its render observer.
pub(crate) fn dispose_scope(scope: ScopeId, observer: ObserverKey) {
    let owned = rt(|rt| {
        rt.dirty_scopes.borrow_mut().remove(&scope);
        rt.owned.borrow_mut().remove(&scope)
    });
    if let Some(owned) = owned {
        for o in owned.observers.into_iter().rev() {
            dispose_observer(o);
        }
        for v in owned.values {
            dispose_value(v);
        }
    }
    dispose_observer(observer);
}

pub(crate) fn has_pending_work() -> bool {
    rt(|rt| {
        !rt.dirty_scopes.borrow().is_empty()
            || !rt.stale_memos.borrow().is_empty()
            || !rt.effects.borrow().is_empty()
    })
}

/// Recomputes stale memos until none are left.
pub(crate) fn process_memos() {
    loop {
        let stale = rt(|rt| std::mem::take(&mut *rt.stale_memos.borrow_mut()));
        if stale.is_empty() {
            return;
        }
        for memo in stale {
            if is_queued(memo) {
                run_observer(memo);
            }
        }
    }
}

pub(crate) fn take_dirty_scopes() -> BTreeSet<ScopeId> {
    rt(|rt| std::mem::take(&mut *rt.dirty_scopes.borrow_mut()))
}

/// Runs every queued effect once, in the order they were queued.
pub(crate) fn run_effects() -> bool {
    let effects = rt(|rt| std::mem::take(&mut *rt.effects.borrow_mut()));
    let ran = !effects.is_empty();
    for effect in effects {
        if is_queued(effect) {
            run_observer(effect);
        }
    }
    ran
}

/// Drops all reactive state on this thread, running effect cleanups.
pub(crate) fn reset() {
    let (observers, values) = rt(|rt| {
        rt.stack.borrow_mut().clear();
        rt.owners.borrow_mut().clear();
        rt.owned.borrow_mut().clear();
        rt.dirty_scopes.borrow_mut().clear();
        rt.stale_memos.borrow_mut().clear();
        rt.effects.borrow_mut().clear();
        (
            rt.observers.borrow_mut().drain(),
            rt.values.borrow_mut().drain(),
        )
    });
    for observer in observers {
        for cleanup in observer.cleanups.into_iter().rev() {
            cleanup();
        }
    }
    drop(values);
}

// ---------------------------------------------------------------------------
// Signal

/// A reactive value. Reading it while a component renders (or a memo or
/// effect runs) subscribes that observer; writing it schedules them.
///
/// `Signal` is a `Copy` handle (`!Send`): the value lives in the runtime and
/// is freed when the component that created it unmounts.
pub struct Signal<T: 'static> {
    key: ValueKey,
    _marker: PhantomData<*const T>,
}

impl<T: 'static> Clone for Signal<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for Signal<T> {}

impl<T: 'static> PartialEq for Signal<T> {
    /// Handle identity: two signals are equal if they are the same signal.
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<T: 'static> Signal<T> {
    /// Creates a signal owned by the component currently rendering (if any).
    /// In components, use [`use_signal`](crate::use_signal) instead.
    pub fn new(value: T) -> Self {
        Signal {
            key: create_value(Box::new(value)),
            _marker: PhantomData,
        }
    }

    /// Calls `f` with the value, subscribing the current observer.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        track(self.key);
        self.with_peek(f)
    }

    /// Like [`with`](Self::with) but does not subscribe.
    pub fn with_peek<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        let cell = value_cell(self.key);
        let value = cell
            .try_borrow()
            .expect("signal read while it is being updated");
        f(value.downcast_ref::<T>().expect("signal type mismatch"))
    }

    /// Returns a clone of the value, subscribing the current observer.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    /// Returns a clone of the value without subscribing.
    pub fn peek(&self) -> T
    where
        T: Clone,
    {
        self.with_peek(T::clone)
    }

    /// Replaces the value and schedules everything that read it.
    pub fn set(&self, value: T) {
        self.update(|v| *v = value);
    }

    /// Mutates the value in place and schedules everything that read it.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let cell = value_cell(self.key);
        let result = {
            let mut value = cell
                .try_borrow_mut()
                .expect("signal updated while it is being read or updated");
            f(value.downcast_mut::<T>().expect("signal type mismatch"))
        };
        notify(self.key);
        result
    }
}

impl<T: fmt::Display + 'static> fmt::Display for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with(|v| v.fmt(f))
    }
}

impl<T: fmt::Debug + 'static> fmt::Debug for Signal<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with_peek(|v| f.debug_tuple("Signal").field(v).finish())
    }
}

impl<T: AddAssign + 'static> AddAssign<T> for Signal<T> {
    fn add_assign(&mut self, rhs: T) {
        self.update(|v| *v += rhs);
    }
}

impl<T: SubAssign + 'static> SubAssign<T> for Signal<T> {
    fn sub_assign(&mut self, rhs: T) {
        self.update(|v| *v -= rhs);
    }
}

// ---------------------------------------------------------------------------
// Memo

/// A derived value, recomputed when the signals it reads change. Its
/// readers are only scheduled when the recomputed value differs (`!=`).
pub struct Memo<T: 'static> {
    value: ValueKey,
    observer: ObserverKey,
    _marker: PhantomData<*const T>,
}

impl<T: 'static> Clone for Memo<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: 'static> Copy for Memo<T> {}

impl<T: 'static> PartialEq for Memo<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<T: PartialEq + 'static> Memo<T> {
    /// Creates a memo owned by the component currently rendering (if any).
    /// In components, use [`use_memo`](crate::use_memo) instead.
    pub fn new(mut compute: impl FnMut() -> T + 'static) -> Self {
        let value = create_value(Box::new(None::<T>));
        let thunk = move || {
            let new = compute();
            let cell = value_cell(value);
            let changed = cell
                .borrow()
                .downcast_ref::<Option<T>>()
                .expect("memo type mismatch")
                .as_ref()
                != Some(&new);
            if changed {
                *cell
                    .borrow_mut()
                    .downcast_mut::<Option<T>>()
                    .expect("memo type mismatch") = Some(new);
                notify(value);
            }
        };
        let observer = create_observer(ObserverKind::Memo(Rc::new(RefCell::new(thunk))));
        run_observer(observer);
        Memo {
            value,
            observer,
            _marker: PhantomData,
        }
    }

    /// Calls `f` with the (up-to-date) value, subscribing the current
    /// observer.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        if is_queued(self.observer) {
            run_observer(self.observer);
        }
        track(self.value);
        let cell = value_cell(self.value);
        let value = cell.borrow();
        f(value
            .downcast_ref::<Option<T>>()
            .expect("memo type mismatch")
            .as_ref()
            .expect("memo read while computing itself"))
    }

    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }
}

impl<T: PartialEq + fmt::Display + 'static> fmt::Display for Memo<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with(|v| v.fmt(f))
    }
}

impl<T: PartialEq + fmt::Debug + 'static> fmt::Debug for Memo<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with(|v| f.debug_tuple("Memo").field(v).finish())
    }
}

// ---------------------------------------------------------------------------
// Effect

/// Creates an effect owned by the component currently rendering (if any).
/// It first runs after the next commit, then again after any commit in which
/// a signal it read changed. In components, use
/// [`use_effect`](crate::use_effect).
pub fn create_effect(f: impl FnMut() + 'static) {
    let observer = create_observer(ObserverKind::Effect(Rc::new(RefCell::new(f))));
    rt(|rt| {
        if let Some(slot) = rt.observers.borrow_mut().get_mut(observer.0) {
            slot.queued = true;
        }
        rt.effects.borrow_mut().push(observer);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn memo_recomputes_lazily_and_only_notifies_on_change() {
        let a = Signal::new(2);
        let runs = Rc::new(Cell::new(0));
        let r = runs.clone();
        let parity = Memo::new(move || {
            r.set(r.get() + 1);
            a.get() % 2
        });
        assert_eq!(parity.get(), 0);
        assert_eq!(runs.get(), 1);

        a.set(4);
        assert_eq!(parity.get(), 0); // pulled while stale
        assert_eq!(runs.get(), 2);

        let effect_runs = Rc::new(Cell::new(0));
        let e = effect_runs.clone();
        create_effect(move || {
            parity.get();
            e.set(e.get() + 1);
        });
        run_effects();
        assert_eq!(effect_runs.get(), 1);

        a.set(6); // parity unchanged -> effect not queued
        process_memos();
        assert!(!run_effects());
        a.set(7);
        process_memos();
        assert!(run_effects());
        assert_eq!(effect_runs.get(), 2);
        reset();
    }

    #[test]
    fn effect_cleanup_runs_before_rerun_and_on_reset() {
        let s = Signal::new(0);
        let log = Rc::new(RefCell::new(Vec::new()));
        let l = log.clone();
        create_effect(move || {
            let v = s.get();
            l.borrow_mut().push(format!("run {v}"));
            let l = l.clone();
            on_cleanup(move || l.borrow_mut().push(format!("cleanup {v}")));
        });
        run_effects();
        s.set(1);
        run_effects();
        reset();
        assert_eq!(*log.borrow(), ["run 0", "cleanup 0", "run 1", "cleanup 1"]);
    }

    #[test]
    fn operators_and_display() {
        let mut s = Signal::new(1);
        s += 2;
        s -= 1;
        assert_eq!(s.to_string(), "2");
        reset();
    }
}
