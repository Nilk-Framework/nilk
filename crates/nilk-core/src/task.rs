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

type Output = Option<Box<dyn Any + Send>>;
type Then = Box<dyn FnOnce(Box<dyn Any>)>;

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
    items: Mutex<Vec<(u64, Output)>>,
    waker: Mutex<Option<Waker>>,
    woken: AtomicBool,
    in_flight: Mutex<usize>,
    idle: Condvar,
}

impl MainQueue {
    fn push(&self, id: u64, output: Output) {
        self.items
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, output));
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

/// Posts the task's result, or `None` if it was dropped without finishing
/// (cancelled or panicked), then marks it finished.
struct Completion {
    queue: Arc<MainQueue>,
    id: u64,
    output: Option<Output>,
}

impl Drop for Completion {
    fn drop(&mut self) {
        self.queue.push(self.id, self.output.take().unwrap_or(None));
        self.queue.finished();
    }
}

struct Pending {
    owner: Option<ScopeId>,
    then: Then,
    abort: tokio::task::AbortHandle,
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
        for (id, output) in items {
            let Some(pending) = PENDING.with_borrow_mut(|p| p.remove(&id)) else {
                continue; // cancelled
            };
            forget_owned(pending.owner, id);
            let Some(value) = output else {
                continue; // panicked
            };
            any = true;
            let then = pending.then;
            let run = move || untrack(|| then(value as Box<dyn Any>));
            match pending.owner {
                Some(owner) => reactive::with_owner(owner, run),
                None => run(),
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
    for p in pending.values() {
        p.abort.abort();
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
        if let Some(p) = PENDING.with_borrow_mut(|p| p.remove(&self.0)) {
            p.abort.abort();
            forget_owned(p.owner, self.0);
        }
    }

    /// Whether the task is still running or its result not yet applied.
    pub fn is_pending(self) -> bool {
        PENDING.with_borrow(|p| p.contains_key(&self.0))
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
    let id = NEXT_ID.with(|n| n.replace(n.get() + 1));
    let queue = QUEUE.with(Arc::clone);
    *queue.in_flight.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    let mut completion = Completion {
        queue,
        id,
        output: None,
    };
    let join = runtime().spawn(async move {
        let value = future.await;
        completion.output = Some(Some(Box::new(value)));
        drop(completion);
    });
    let owner = reactive::current_owner();
    let then: Then = Box::new(move |value| {
        then(*value.downcast::<T>().expect("task output type"));
    });
    PENDING.with_borrow_mut(|p| {
        p.insert(
            id,
            Pending {
                owner,
                then,
                abort: join.abort_handle(),
            },
        )
    });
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
    TaskHandle(id)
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
