//! Async tasks.
//!
//! Futures run on a shared background pool (a multi-thread tokio runtime,
//! started on first use). Their results are posted back to the UI thread
//! that spawned them and applied at the start of its next flush, so the
//! closures that receive them may touch signals and other `!Send` state.
//!
//! A task spawned while a component renders, or from one of its event
//! handlers or effects, belongs to that component: it is cancelled when the
//! component unmounts, and its result is then dropped.
//!
//! The platform wakes the UI thread when a result arrives through
//! [`Backend::waker`](crate::Backend::waker).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::hooks::{use_hook, use_signal};
use crate::reactive::{self, ScopeId, Signal, create_effect, on_cleanup, untrack};

/// Wakes the UI thread (asks the platform to flush) from any thread.
pub(crate) type Waker = Arc<dyn Fn() + Send + Sync>;

/// What a task sends to the UI thread.
enum Msg {
    /// A result (the only one of `spawn_then`, one of many of `spawn_each`).
    Item(Box<dyn Any + Send>),
    /// The task finished, was cancelled or panicked.
    Done,
}
type Then = Rc<RefCell<dyn FnMut(Box<dyn Any>)>>;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .clamp(1, 4);
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .thread_name("nilk-task")
            .enable_all()
            .build()
            .expect("failed to start the nilk task runtime")
    })
}

/// Results waiting for one UI thread. Shared with the pool.
struct MainQueue {
    items: Mutex<Vec<(u64, Msg)>>,
    waker: Mutex<Option<Waker>>,
    woken: AtomicBool,
    in_flight: Mutex<usize>,
    idle: Condvar,
}

impl MainQueue {
    fn push(&self, id: u64, msg: Msg) {
        self.items
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, msg));
        if !self.woken.swap(true, Ordering::AcqRel) {
            let waker = self.waker.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(waker) = waker {
                waker();
            }
        }
    }

    fn finished(&self) {
        let mut n = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        *n = n.saturating_sub(1);
        if *n == 0 {
            self.idle.notify_all();
        }
    }
}

/// Posts the task's result (if it has one: not when it was cancelled or
/// panicked), then `Done`, and marks it finished.
struct Completion {
    queue: Arc<MainQueue>,
    id: u64,
    output: Option<Box<dyn Any + Send>>,
}

impl Drop for Completion {
    fn drop(&mut self) {
        if let Some(output) = self.output.take() {
            self.queue.push(self.id, Msg::Item(output));
        }
        self.queue.push(self.id, Msg::Done);
        self.queue.finished();
    }
}

/// Sends results from a task started with [`spawn_each`] to the UI thread.
pub struct Emitter<T> {
    queue: Arc<MainQueue>,
    id: u64,
    _item: std::marker::PhantomData<fn(T)>,
}

impl<T: Send + 'static> Emitter<T> {
    /// Hands `item` to the task's `each` closure, on the UI thread.
    pub fn emit(&self, item: T) {
        self.queue.push(self.id, Msg::Item(Box::new(item)));
    }
}

struct Pending {
    owner: Option<ScopeId>,
    then: Then,
    /// Stops the task: aborts its future, or unsubscribes a sink.
    stop: Option<Box<dyn FnOnce()>>,
}

impl Pending {
    fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

thread_local! {
    static QUEUE: Arc<MainQueue> = Arc::new(MainQueue {
        items: Mutex::new(Vec::new()),
        waker: Mutex::new(None),
        woken: AtomicBool::new(false),
        in_flight: Mutex::new(0),
        idle: Condvar::new(),
    });
    static PENDING: RefCell<HashMap<u64, Pending>> = RefCell::new(HashMap::new());
    // Tasks per owning component, cancelled when it unmounts. Already
    // `const`; clippy 1.100 still flags it.
    #[allow(clippy::missing_const_for_thread_local)]
    static OWNED: RefCell<BTreeMap<ScopeId, BTreeSet<u64>>> = const { RefCell::new(BTreeMap::new()) };
    #[allow(clippy::missing_const_for_thread_local)]
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

/// Sets the function that wakes this UI thread when a result arrives.
pub(crate) fn set_waker(waker: Option<Waker>) {
    QUEUE.with(|q| *q.waker.lock().unwrap_or_else(|e| e.into_inner()) = waker);
}

/// Applies the results that arrived, in order. Returns whether any did.
pub(crate) fn drain() -> bool {
    let mut any = false;
    loop {
        let items = QUEUE.with(|q| {
            q.woken.store(false, Ordering::Release);
            std::mem::take(&mut *q.items.lock().unwrap_or_else(|e| e.into_inner()))
        });
        if items.is_empty() {
            return any;
        }
        for (id, msg) in items {
            match msg {
                Msg::Done => {
                    if let Some(p) = PENDING.with_borrow_mut(|p| p.remove(&id)) {
                        forget_owned(p.owner, id);
                    }
                }
                Msg::Item(value) => {
                    let found =
                        PENDING.with_borrow(|p| p.get(&id).map(|p| (p.owner, p.then.clone())));
                    let Some((owner, then)) = found else {
                        continue; // cancelled
                    };
                    any = true;
                    let run = move || untrack(|| (then.borrow_mut())(value as Box<dyn Any>));
                    match owner {
                        Some(owner) => reactive::with_owner(owner, run),
                        None => run(),
                    }
                }
            }
        }
    }
}

fn forget_owned(owner: Option<ScopeId>, id: u64) {
    if let Some(owner) = owner {
        OWNED.with_borrow_mut(|o| {
            if let Some(set) = o.get_mut(&owner) {
                set.remove(&id);
            }
        });
    }
}

/// Blocks until no task spawned from this thread is running, or `timeout`
/// passes; then returns whether results wait to be applied by a flush.
/// For tests (`nilk-test`'s `TestApp::settle`).
#[doc(hidden)]
pub fn wait_idle(timeout: Duration) -> bool {
    QUEUE.with(|q| {
        let deadline = Instant::now() + timeout;
        let mut n = q.in_flight.lock().unwrap_or_else(|e| e.into_inner());
        while *n > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            n = q
                .idle
                .wait_timeout(n, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        drop(n);
        !q.items.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    })
}

/// Number of tasks spawned from this thread that have not finished.
#[doc(hidden)]
pub fn in_flight() -> usize {
    QUEUE.with(|q| *q.in_flight.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Cancels every task (when the `VirtualDom` is dropped).
pub(crate) fn reset() {
    let pending = PENDING.with_borrow_mut(std::mem::take);
    for mut p in pending.into_values() {
        p.stop();
    }
    OWNED.with_borrow_mut(BTreeMap::clear);
    QUEUE.with(|q| q.items.lock().unwrap_or_else(|e| e.into_inner()).clear());
}

/// A running task. Dropping the handle does not cancel it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TaskHandle(u64);

impl TaskHandle {
    /// Cancels the task: its future is dropped at its next `.await`, and its
    /// result is never applied. Does nothing once it finished.
    pub fn cancel(self) {
        if let Some(mut p) = PENDING.with_borrow_mut(|p| p.remove(&self.0)) {
            p.stop();
            forget_owned(p.owner, self.0);
        }
    }

    /// Whether the task is still running or its result not yet applied.
    pub fn is_pending(self) -> bool {
        PENDING.with_borrow(|p| p.contains_key(&self.0))
    }
}

/// Starts the future `make` returns on the pool, with `then` receiving
/// what it sends on the UI thread; registers it with its owner.
fn spawn_inner<F>(make: impl FnOnce(&Arc<MainQueue>, u64) -> F, then: Then) -> TaskHandle
where
    F: Future<Output = Option<Box<dyn Any + Send>>> + Send + 'static,
{
    let id = NEXT_ID.with(|n| n.replace(n.get() + 1));
    let queue = QUEUE.with(Arc::clone);
    *queue.in_flight.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    let future = crate::plugin::scoped(make(&queue, id));
    let mut completion = Completion {
        queue,
        id,
        output: None,
    };
    let join = runtime().spawn(async move {
        completion.output = future.await;
        drop(completion);
    });
    let abort = join.abort_handle();
    register(id, then, Some(Box::new(move || abort.abort())));
    TaskHandle(id)
}

/// Records a task (or sink) and ties it to the current owner.
fn register(id: u64, then: Then, stop: Option<Box<dyn FnOnce()>>) {
    let owner = reactive::current_owner();
    PENDING.with_borrow_mut(|p| p.insert(id, Pending { owner, then, stop }));
    if let Some(owner) = owner {
        let first = OWNED.with_borrow_mut(|o| {
            let first = !o.contains_key(&owner);
            o.entry(owner).or_default().insert(id);
            first
        });
        if first {
            reactive::on_dispose(owner, move || {
                let ids = OWNED
                    .with_borrow_mut(|o| o.remove(&owner))
                    .unwrap_or_default();
                for id in ids {
                    TaskHandle(id).cancel();
                }
            });
        }
    }
}

/// Where another thread delivers items for a UI-thread callback, without a
/// task on the pool (plugin events).
#[derive(Clone)]
pub(crate) struct Sink {
    queue: Arc<MainQueue>,
    id: u64,
}

impl Sink {
    pub(crate) fn push<T: Send + 'static>(&self, item: T) {
        self.queue.push(self.id, Msg::Item(Box::new(item)));
    }
}

/// A sink whose items reach `each`, owned like a task: its handle cancels
/// it. Call [`set_stop`] to learn when it is cancelled.
pub(crate) fn sink<T: 'static>(mut each: impl FnMut(T) + 'static) -> (TaskHandle, Sink) {
    let id = NEXT_ID.with(|n| n.replace(n.get() + 1));
    let then: Then = Rc::new(RefCell::new(move |value: Box<dyn Any>| {
        each(*value.downcast::<T>().expect("sink item type"));
    }));
    register(id, then, None);
    let queue = QUEUE.with(Arc::clone);
    (TaskHandle(id), Sink { queue, id })
}

/// Hands values from any thread to a callback on the UI thread, which
/// gets them during the next flush, in order. Unlike [`spawn_each`] there
/// is no task on the background pool, so `TestApp::settle` doesn't wait
/// for it: use it to follow something that lives on (a wallet's events,
/// say). Clones send to the same callback.
pub struct UiSender<T> {
    sink: Sink,
    _item: std::marker::PhantomData<fn(T)>,
}

impl<T> Clone for UiSender<T> {
    fn clone(&self) -> Self {
        UiSender {
            sink: self.sink.clone(),
            _item: std::marker::PhantomData,
        }
    }
}

impl<T: Send + 'static> UiSender<T> {
    /// Queues `value` for the callback. Values sent after the handle is
    /// cancelled are dropped.
    pub fn send(&self, value: T) {
        self.sink.push(value);
    }
}

/// A callback on this (the UI) thread, and a [`UiSender`] other threads
/// use to reach it. Owned like [`spawn_then`]: made while a component
/// renders, it stops when the component unmounts; cancel the handle to
/// stop it sooner, and see [`on_cancel`] to learn when it stops.
pub fn ui_channel<T: Send + 'static>(each: impl FnMut(T) + 'static) -> (TaskHandle, UiSender<T>) {
    let (handle, sink) = sink(each);
    (
        handle,
        UiSender {
            sink,
            _item: std::marker::PhantomData,
        },
    )
}

/// Runs `stop` on the UI thread when `task` is cancelled, or when the
/// component that owns it unmounts (at once if that already happened).
pub fn on_cancel(task: TaskHandle, stop: impl FnOnce() + 'static) {
    set_stop(task, stop);
}

/// Runs `stop` when `task` is cancelled (at once if it already was).
pub(crate) fn set_stop(task: TaskHandle, stop: impl FnOnce() + 'static) {
    let missing = PENDING.with_borrow_mut(|p| match p.get_mut(&task.0) {
        Some(p) => {
            p.stop = Some(Box::new(stop));
            None
        }
        None => Some(stop),
    });
    if let Some(stop) = missing {
        stop();
    }
}

/// Runs `future` on the background pool, then calls `then` with its output
/// on this (the UI) thread, during the next flush. `then` may change
/// signals.
///
/// Called while a component renders, or from its handlers or effects, the
/// task is cancelled when that component unmounts.
pub fn spawn_then<T, F>(future: F, then: impl FnOnce(T) + 'static) -> TaskHandle
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let mut then = Some(then);
    let then: Then = Rc::new(RefCell::new(move |value: Box<dyn Any>| {
        if let Some(then) = then.take() {
            then(*value.downcast::<T>().expect("task output type"));
        }
    }));
    spawn_inner(
        |_, _| async move { Some(Box::new(future.await) as Box<dyn Any + Send>) },
        then,
    )
}

/// Runs the future `make` returns on the background pool; each item it
/// sends with [`Emitter::emit`] reaches `each` on the UI thread, in order.
/// For streams of results (events, progress). Owned like
/// [`spawn_then`]: cancelling the task stops it, and items not yet
/// applied are dropped.
pub fn spawn_each<T, F>(
    make: impl FnOnce(Emitter<T>) -> F,
    mut each: impl FnMut(T) + 'static,
) -> TaskHandle
where
    F: Future<Output = ()> + Send + 'static,
    T: Send + 'static,
{
    let then: Then = Rc::new(RefCell::new(move |value: Box<dyn Any>| {
        each(*value.downcast::<T>().expect("task item type"));
    }));
    spawn_inner(
        |queue, id| {
            let future = make(Emitter {
                queue: queue.clone(),
                id,
                _item: std::marker::PhantomData,
            });
            async move {
                future.await;
                None
            }
        },
        then,
    )
}

/// Runs `future` on the background pool. See [`spawn_then`].
pub fn spawn<F>(future: F) -> TaskHandle
where
    F: Future<Output = ()> + Send + 'static,
{
    spawn_then(future, |()| {})
}

/// Waits for `duration` (in a task).
pub async fn sleep(duration: Duration) {
    tokio::time::sleep(duration).await;
}

// ---------------------------------------------------------------------------
// Hooks

/// The state of a [`use_future`].
pub struct UseFuture<T: 'static> {
    value: Signal<Option<T>>,
    task: Signal<Option<TaskHandle>>,
    start: Signal<Rc<dyn Fn()>>,
}

impl<T> Clone for UseFuture<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for UseFuture<T> {}

impl<T: 'static> UseFuture<T> {
    /// The output, once the future finished (kept while it restarts).
    pub fn value(&self) -> Option<T>
    where
        T: Clone,
    {
        self.value.get()
    }

    /// Reads the output without cloning it.
    pub fn with<R>(&self, f: impl FnOnce(Option<&T>) -> R) -> R {
        self.value.with(|v| f(v.as_ref()))
    }

    /// Whether the future is running.
    pub fn pending(&self) -> bool {
        self.task.with(|t| t.is_some_and(TaskHandle::is_pending))
    }

    /// Cancels the running future, if any, and starts a new one.
    pub fn restart(&self) {
        let start = self.start.with_peek(Rc::clone);
        start();
    }

    /// Cancels the running future, if any.
    pub fn cancel(&self) {
        if let Some(task) = self.task.peek() {
            task.cancel();
            self.task.set(None);
        }
    }
}

/// Runs the future `make` returns when the component mounts, and makes its
/// output available as a signal. `make` is captured on the first render;
/// call [`UseFuture::restart`] to run it again. Cancelled on unmount.
#[track_caller]
pub fn use_future<T, Fut>(make: impl Fn() -> Fut + 'static) -> UseFuture<T>
where
    T: Send + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    let value = use_signal(|| None::<T>);
    let task = use_signal(|| None::<TaskHandle>);
    let start = use_hook(|| {
        let start: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(old) = task.peek() {
                old.cancel();
            }
            let handle = spawn_then(make(), move |v| {
                value.set(Some(v));
                task.set(None);
            });
            task.set(Some(handle));
        });
        start();
        Signal::new(start)
    });
    UseFuture { value, task, start }
}

/// Whether a [`Resource`] is loading, loaded or failed.
#[derive(Clone, Debug, PartialEq)]
pub enum ResourceState<T, E> {
    Loading,
    Ready(T),
    Failed(E),
}

struct ResourceData<T, E> {
    data: Option<T>,
    error: Option<E>,
    loading: bool,
}

/// Data loaded by [`use_resource`].
pub struct Resource<T: 'static, E: 'static> {
    inner: Signal<ResourceData<T, E>>,
    trigger: Signal<u64>,
}

impl<T, E> Clone for Resource<T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, E> Copy for Resource<T, E> {}

impl<T: 'static, E: 'static> Resource<T, E> {
    /// `Loading` while a fetch runs, else the outcome of the last one.
    pub fn state(&self) -> ResourceState<T, E>
    where
        T: Clone,
        E: Clone,
    {
        self.inner.with(|r| {
            if r.loading {
                ResourceState::Loading
            } else if let Some(e) = &r.error {
                ResourceState::Failed(e.clone())
            } else if let Some(d) = &r.data {
                ResourceState::Ready(d.clone())
            } else {
                ResourceState::Loading
            }
        })
    }

    /// The last data loaded, kept while a new fetch runs (and after it
    /// fails).
    pub fn data(&self) -> Option<T>
    where
        T: Clone,
    {
        self.inner.with(|r| r.data.clone())
    }

    /// Reads the last data loaded without cloning it.
    pub fn with<R>(&self, f: impl FnOnce(Option<&T>) -> R) -> R {
        self.inner.with(|r| f(r.data.as_ref()))
    }

    /// The error of the last fetch, if it failed.
    pub fn error(&self) -> Option<E>
    where
        E: Clone,
    {
        self.inner.with(|r| r.error.clone())
    }

    /// Whether a fetch is running.
    pub fn loading(&self) -> bool {
        self.inner.with(|r| r.loading)
    }

    /// Fetches again with the same dependencies.
    pub fn refetch(&self) {
        self.trigger.update(|n| *n += 1);
    }
}

/// Loads data with `fetch(deps)` on the background pool, after the
/// component mounts and again whenever `deps` changes (compared with the
/// value of the previous render) or [`Resource::refetch`] is called. A
/// fetch still running when a new one starts, or when the component
/// unmounts, is cancelled.
///
/// `fetch` is captured on the first render: pass everything it needs in
/// `deps`.
#[track_caller]
pub fn use_resource<D, T, E, Fut>(deps: D, fetch: impl Fn(D) -> Fut + 'static) -> Resource<T, E>
where
    D: PartialEq + Clone + 'static,
    T: Send + 'static,
    E: Send + 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    let (inner, trigger, deps_signal) = use_hook(|| {
        let inner = Signal::new(ResourceData {
            data: None,
            error: None,
            loading: true,
        });
        let trigger = Signal::new(0u64);
        let deps_signal = Signal::new(deps.clone());
        create_effect(move || {
            trigger.with(|_| ());
            let d = deps_signal.get();
            let task = untrack(|| {
                if !inner.with_peek(|r| r.loading) {
                    inner.update(|r| r.loading = true);
                }
                spawn_then(fetch(d), move |result| {
                    inner.update(|r| {
                        r.loading = false;
                        match result {
                            Ok(data) => {
                                r.data = Some(data);
                                r.error = None;
                            }
                            Err(e) => r.error = Some(e),
                        }
                    })
                })
            });
            on_cleanup(move || task.cancel());
        });
        (inner, trigger, deps_signal)
    });
    if deps_signal.with_peek(|d| *d != deps) {
        deps_signal.set(deps);
    }
    Resource { inner, trigger }
}
