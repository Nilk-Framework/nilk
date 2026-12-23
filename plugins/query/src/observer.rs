//! `use_query`: a component using a query.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::{Duration, Instant};

use nilk::{Signal, create_effect, on_cleanup, untrack, use_hook};
use serde::Serialize;

use crate::client::{FetchStatus, Observer, QueryClient, QueryFilters, Status, downcast};
use crate::key::QueryKey;
use crate::options::{Config, Placeholder, QueryOptions, query_options};
use crate::use_query_client;

/// What a component sees of a query.
pub(crate) struct Snapshot<U, E> {
    data: Option<Rc<U>>,
    error: Option<Rc<E>>,
    failure_reason: Option<Rc<E>>,
    data_updated_at: Option<Instant>,
    error_updated_at: Option<Instant>,
    failure_count: u32,
    fetching: bool,
    paused: bool,
    placeholder: bool,
    fetched: bool,
    fetched_after_mount: bool,
    invalidated: bool,
}

fn same_rc<T>(a: &Option<Rc<T>>, b: &Option<Rc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl<U, E> PartialEq for Snapshot<U, E> {
    fn eq(&self, o: &Self) -> bool {
        same_rc(&self.data, &o.data)
            && same_rc(&self.error, &o.error)
            && same_rc(&self.failure_reason, &o.failure_reason)
            && self.data_updated_at == o.data_updated_at
            && self.error_updated_at == o.error_updated_at
            && self.failure_count == o.failure_count
            && self.fetching == o.fetching
            && self.paused == o.paused
            && self.placeholder == o.placeholder
            && self.fetched == o.fetched
            && self.fetched_after_mount == o.fetched_after_mount
            && self.invalidated == o.invalidated
    }
}

/// The typed half of a [`Query`], erased so the handle needs only `U, E`.
trait Source<U, E> {
    fn snapshot(&self) -> Snapshot<U, E>;
    fn is_stale(&self) -> bool;
    fn refetch(&self);
    fn key(&self) -> QueryKey;
}

struct ObserverCell<K, T, E, U> {
    id: u64,
    client: QueryClient,
    options: RefCell<QueryOptions<K, T, E, U>>,
    config: RefCell<Config>,
    /// The key the component is attached to (set by the effect, so it can
    /// lag a render behind `options`).
    mounted: RefCell<Option<QueryKey>>,
    /// The data of the key before this one, for `keep_previous_data`.
    previous: RefCell<Option<Rc<T>>>,
    /// The last `select` result, and the data it came from.
    selected: RefCell<Option<(Rc<T>, Rc<U>)>>,
    /// What the component last rendered or was told about.
    last: RefCell<Option<Snapshot<U, E>>>,
    /// Fetch counts when the component mounted.
    counts_at_mount: Cell<u32>,
    version: Signal<u64>,
}

impl<K, T, E, U> ObserverCell<K, T, E, U>
where
    K: Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    U: PartialEq + 'static,
{
    fn new(client: QueryClient, options: QueryOptions<K, T, E, U>) -> Self {
        let config = client.ensure(&options);
        ObserverCell {
            id: client.next_id(),
            client,
            options: RefCell::new(options),
            config: RefCell::new(config),
            mounted: RefCell::new(None),
            previous: RefCell::new(None),
            selected: RefCell::new(None),
            last: RefCell::new(None),
            counts_at_mount: Cell::new(0),
            version: Signal::new(0),
        }
    }

    fn key_now(&self) -> QueryKey {
        self.options.borrow().key.clone()
    }

    /// The options of a new render.
    fn set_options(&self, options: QueryOptions<K, T, E, U>) {
        let old = self.key_now();
        if old != options.key && matches!(options.placeholder, Placeholder::KeepPrevious) {
            // What the component showed for the old key becomes the
            // placeholder for the new one.
            let shown = self
                .entry_data(&old)
                .or_else(|| self.previous.borrow().clone());
            *self.previous.borrow_mut() = shown;
        }
        let config = self.client.ensure(&options);
        *self.config.borrow_mut() = config;
        *self.options.borrow_mut() = options;
        // A new interval (or `enabled`) applies from this render; a new
        // key is attached by the effect.
        let mounted = self.mounted.borrow().clone();
        if mounted.as_ref() == Some(&self.key_now())
            && let Some(key) = mounted
        {
            self.client.sync_interval(&key);
        }
    }

    fn entry_data(&self, key: &QueryKey) -> Option<Rc<T>> {
        let data = self.client.with_entry(key, |e| e.data.clone()).flatten()?;
        Some(downcast::<T>(key, data))
    }

    fn select(&self, data: Rc<T>) -> Rc<U> {
        let options = self.options.borrow();
        let Some(f) = &options.select else {
            // Without `select`, `U` is `T`.
            return (data as Rc<dyn Any>)
                .downcast::<U>()
                .unwrap_or_else(|_| unreachable!("a query without select shows its data"));
        };
        let mut memo = self.selected.borrow_mut();
        if let Some((source, out)) = &*memo
            && Rc::ptr_eq(source, &data)
        {
            return out.clone();
        }
        let new = f(&data);
        let out = match &*memo {
            Some((_, old)) if **old == new => old.clone(),
            _ => Rc::new(new),
        };
        *memo = Some((data, out.clone()));
        out
    }

    /// Fetch if the component's options say so, as it starts using the key.
    fn mount(self: &Rc<Self>) {
        let options = self.options.borrow().clone();
        let config = self.client.ensure(&options);
        *self.config.borrow_mut() = config.clone();
        let key = options.key.clone();
        self.client.attach(&key, self.clone() as Rc<dyn Observer>);
        *self.mounted.borrow_mut() = Some(key.clone());
        let now = self.client.now();
        let (counts, fetch) = self
            .client
            .with_entry(&key, |e| {
                let fetch = options.enabled
                    && !e.has_fetch()
                    && (e.data.is_none()
                        || config
                            .refetch_on_mount
                            .wants(e.is_stale_by_time(config.stale_time, now)));
                (e.data_update_count + e.error_update_count, fetch)
            })
            .unwrap_or((0, false));
        self.counts_at_mount.set(counts);
        if fetch {
            self.client.fetch(&key, false);
        }
        self.changed();
    }

    fn unmount(&self) {
        if let Some(key) = self.mounted.borrow_mut().take() {
            self.client.detach(&key, self.id);
        }
    }

    /// Notes what the component rendered, so it is only told of changes.
    fn record(&self) {
        let now = self.snapshot();
        *self.last.borrow_mut() = Some(now);
    }
}

impl<K, T, E, U> Observer for ObserverCell<K, T, E, U>
where
    K: Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    U: PartialEq + 'static,
{
    fn id(&self) -> u64 {
        self.id
    }

    fn changed(&self) {
        let now = self.snapshot();
        let changed = self.last.borrow().as_ref() != Some(&now);
        if changed {
            *self.last.borrow_mut() = Some(now);
            self.version.update(|v| *v += 1);
        }
    }

    fn enabled(&self) -> bool {
        self.options.borrow().enabled
    }

    fn stale_time(&self) -> Duration {
        self.config.borrow().stale_time
    }

    fn config(&self) -> Config {
        self.config.borrow().clone()
    }
}

impl<K, T, E, U> Source<U, E> for ObserverCell<K, T, E, U>
where
    K: Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    U: PartialEq + 'static,
{
    fn snapshot(&self) -> Snapshot<U, E> {
        let key = self.key_now();
        let at_mount = self.counts_at_mount.get();
        let entry = self.client.with_entry(&key, |e| {
            (
                e.data.clone(),
                e.error.clone(),
                e.failure_reason.clone(),
                e.data_updated_at,
                e.error_updated_at,
                e.failure_count,
                (e.is_fetching(), e.is_paused()),
                e.data_update_count + e.error_update_count,
                e.invalidated,
            )
        });
        let (data, error, reason, data_at, error_at, failures, fetch, counts, invalidated) =
            entry.unwrap_or((None, None, None, None, None, 0, (false, false), 0, false));
        let (fetching, paused) = fetch;
        let mut data = data.map(|d| downcast::<T>(&key, d));
        let error = error.map(|e| downcast::<E>(&key, e));
        let failure_reason = reason.map(|e| downcast::<E>(&key, e));
        let mut placeholder = false;
        if data.is_none() && error.is_none() {
            let shown = match &self.options.borrow().placeholder {
                Placeholder::None => None,
                Placeholder::Value(v) => Some(v.clone()),
                Placeholder::KeepPrevious => self.previous.borrow().clone(),
            };
            placeholder = shown.is_some();
            data = shown;
        }
        Snapshot {
            data: data.map(|d| self.select(d)),
            error,
            failure_reason,
            data_updated_at: data_at,
            error_updated_at: error_at,
            failure_count: failures,
            fetching,
            paused,
            placeholder,
            fetched: counts > 0,
            fetched_after_mount: self.mounted.borrow().is_some() && counts > at_mount,
            invalidated,
        }
    }

    fn is_stale(&self) -> bool {
        let stale_time = self.config.borrow().stale_time;
        let now = self.client.now();
        self.client
            .with_entry(&self.key_now(), |e| e.is_stale_by_time(stale_time, now))
            .unwrap_or(true)
    }

    fn refetch(&self) {
        let options = self.options.borrow().clone();
        self.client.ensure(&options);
        self.client.fetch(&options.key, true);
    }

    fn key(&self) -> QueryKey {
        self.key_now()
    }
}

/// A query's data and state, as [`QueryStatus`] puts them together.
#[derive(Clone, Debug, PartialEq)]
pub enum QueryStatus<T, E> {
    /// No data yet (and no placeholder).
    Pending,
    /// The last fetch failed. [`Query::data`] may still hold older data.
    Error(E),
    /// There is data: fetched, initial, or a placeholder.
    Success(T),
}

/// A query used by a component ([`use_query`]). Reading it subscribes the
/// component, which re-renders when what it reads changes. It is `Copy`:
/// move it into handlers freely.
pub struct Query<T: 'static, E: 'static> {
    version: Signal<u64>,
    source: Signal<Rc<dyn Source<T, E>>>,
}

impl<T, E> Clone for Query<T, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T, E> Copy for Query<T, E> {}

impl<T: 'static, E: 'static> Query<T, E> {
    /// Subscribes the component to the query without reading it.
    pub(crate) fn track(&self) {
        self.version.with(|_| ());
    }

    fn snapshot(&self) -> Snapshot<T, E> {
        self.version.with(|_| ());
        self.source.with_peek(|s| s.snapshot())
    }

    /// Whether the query is pending, failed or has data, with the data or
    /// error.
    pub fn status(&self) -> QueryStatus<T, E>
    where
        T: Clone,
        E: Clone,
    {
        let s = self.snapshot();
        if let Some(e) = s.error {
            QueryStatus::Error((*e).clone())
        } else if let Some(d) = s.data {
            QueryStatus::Success((*d).clone())
        } else {
            QueryStatus::Pending
        }
    }

    /// The status without the data or error.
    pub fn status_kind(&self) -> Status {
        let s = self.snapshot();
        if s.error.is_some() {
            Status::Error
        } else if s.data.is_some() {
            Status::Success
        } else {
            Status::Pending
        }
    }

    /// Whether a fetch is running, waits for the network, or neither.
    pub fn fetch_status(&self) -> FetchStatus {
        let s = self.snapshot();
        if s.fetching {
            FetchStatus::Fetching
        } else if s.paused {
            FetchStatus::Paused
        } else {
            FetchStatus::Idle
        }
    }

    /// The data (or placeholder), kept while the query refetches and
    /// after a refetch fails.
    pub fn data(&self) -> Option<T>
    where
        T: Clone,
    {
        self.snapshot().data.map(|d| (*d).clone())
    }

    /// The data, shared rather than cloned.
    pub fn data_rc(&self) -> Option<Rc<T>> {
        self.snapshot().data
    }

    /// Reads the data without cloning it.
    pub fn with_data<R>(&self, f: impl FnOnce(Option<&T>) -> R) -> R {
        f(self.snapshot().data.as_deref())
    }

    /// The error of the last fetch, if it failed after its retries.
    pub fn error(&self) -> Option<E>
    where
        E: Clone,
    {
        self.snapshot().error.map(|e| (*e).clone())
    }

    /// When the data was last fetched or set.
    pub fn data_updated_at(&self) -> Option<Instant> {
        self.snapshot().data_updated_at
    }

    /// When the last fetch failed.
    pub fn error_updated_at(&self) -> Option<Instant> {
        self.snapshot().error_updated_at
    }

    /// How many attempts of the current (or last) fetch have failed.
    pub fn failure_count(&self) -> u32 {
        self.snapshot().failure_count
    }

    /// The error of the last failed attempt, even while retrying.
    pub fn failure_reason(&self) -> Option<E>
    where
        E: Clone,
    {
        self.snapshot().failure_reason.map(|e| (*e).clone())
    }

    /// No data yet, and no error.
    pub fn is_pending(&self) -> bool {
        let s = self.snapshot();
        s.data.is_none() && s.error.is_none()
    }

    /// Fetching for the first time: pending and fetching. Show a spinner.
    pub fn is_loading(&self) -> bool {
        let s = self.snapshot();
        s.data.is_none() && s.error.is_none() && s.fetching
    }

    /// The last fetch failed.
    pub fn is_error(&self) -> bool {
        self.snapshot().error.is_some()
    }

    /// There is data, and the last fetch didn't fail.
    pub fn is_success(&self) -> bool {
        let s = self.snapshot();
        s.error.is_none() && s.data.is_some()
    }

    /// A fetch is running, the first or a later one.
    pub fn is_fetching(&self) -> bool {
        self.snapshot().fetching
    }

    /// A fetch waits for the device to come back online
    /// ([`NetworkMode`](crate::NetworkMode)). A query with no data yet is
    /// then pending, but not loading: show "offline" rather than a
    /// spinner.
    pub fn is_paused(&self) -> bool {
        self.snapshot().paused
    }

    /// A fetch is running and there's already data (or an error) to show.
    pub fn is_refetching(&self) -> bool {
        let s = self.snapshot();
        s.fetching && (s.data.is_some() || s.error.is_some())
    }

    /// The data shown is a placeholder, not the query's own.
    pub fn is_placeholder_data(&self) -> bool {
        self.snapshot().placeholder
    }

    /// The query has been fetched at least once (by any component).
    pub fn is_fetched(&self) -> bool {
        self.snapshot().fetched
    }

    /// The query has been fetched since this component started using it.
    pub fn is_fetched_after_mount(&self) -> bool {
        self.snapshot().fetched_after_mount
    }

    /// The data is older than the query's `stale_time`, invalidated, or
    /// missing. Computed when read: becoming stale doesn't re-render.
    pub fn is_stale(&self) -> bool {
        self.version.with(|_| ());
        self.source.with_peek(|s| s.is_stale())
    }

    /// The data was invalidated and not fetched since.
    pub fn is_invalidated(&self) -> bool {
        self.snapshot().invalidated
    }

    /// Fetches again now, even if disabled or fresh, cancelling a fetch
    /// that is running.
    pub fn refetch(&self) {
        self.source.with_peek(|s| s.refetch());
    }

    /// The query's key.
    pub fn key(&self) -> QueryKey {
        self.source.with_peek(|s| s.key())
    }
}

/// Uses the query `key`, whose data `fetch(key)` fetches, with the client's
/// default options. See [`use_query_with`] for options.
///
/// The data is cached by key and shared: every component using the same
/// key shares the data and a single request. A component that mounts
/// while the data is fresh shows it at once without fetching; while it is
/// stale, shows it and refetches. When `key` changes on a later render the
/// component switches to the new query.
///
/// ```ignore
/// let notes = use_query(("notes", filter.get()), |(_, f)| async move {
///     nilk_http::get(&format!("{API}/notes?f={f}")).send().await?
///         .error_for_status()?.json::<Vec<Note>>()
/// });
/// ```
pub fn use_query<K, T, E, Fut>(key: K, fetch: impl Fn(K) -> Fut + 'static) -> Query<T, E>
where
    K: Serialize + Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    use_query_with(query_options(key, fetch))
}

/// Uses the query `options` describe ([`query_options`]).
///
/// Options are read on every render: a change of key or `enabled` is acted
/// on after the render, the rest applies from then on.
pub fn use_query_with<K, T, E, U>(options: QueryOptions<K, T, E, U>) -> Query<U, E>
where
    K: Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    U: PartialEq + 'static,
{
    let client = use_query_client();
    let deps_now = (options.key.clone(), options.enabled);
    let mut first = false;
    let (cell, deps, query) = use_hook(|| {
        first = true;
        let cell = Rc::new(ObserverCell::new(client, options.clone()));
        let deps = Signal::new(deps_now.clone());
        let c = cell.clone();
        create_effect(move || {
            deps.with(|_| ());
            untrack(|| c.mount());
            let c = c.clone();
            on_cleanup(move || c.unmount());
        });
        let source: Rc<dyn Source<U, E>> = cell.clone();
        let query = Query {
            version: cell.version,
            source: Signal::new(source),
        };
        (cell, deps, query)
    });
    if !first {
        cell.set_options(options);
    }
    cell.record();
    if deps.with_peek(|d| *d != deps_now) {
        deps.set(deps_now);
    }
    query
}

/// How many of the queries `filters` match are fetching: for an activity
/// indicator. The component re-renders when the number changes. `filters`
/// are read on the first render only.
///
/// ```ignore
/// let busy = use_is_fetching(QueryFilters::all()) > 0;
/// ```
pub fn use_is_fetching(filters: impl Into<QueryFilters>) -> usize {
    let client = use_query_client();
    let filters = filters.into();
    let count = use_hook(|| {
        let count = Signal::new(client.is_fetching(filters.clone()));
        let id = client.next_id();
        let c = client.clone();
        client.add_listener(
            id,
            Rc::new(move || {
                let n = c.is_fetching(filters.clone());
                if count.peek() != n {
                    count.set(n);
                }
            }),
        );
        create_effect(move || {
            let client = client.clone();
            on_cleanup(move || client.remove_listener(id));
        });
        count
    });
    count.get()
}

type CellRc<K, T, E, U> = Rc<ObserverCell<K, T, E, U>>;

type Shown<K, T, E, U> = Vec<(CellRc<K, T, E, U>, Query<U, E>)>;
type Attached<K, T, E, U> = Vec<(CellRc<K, T, E, U>, QueryKey, bool)>;

/// The state of a [`use_queries`].
struct Many<K, T, E: 'static, U: 'static> {
    /// This render's queries, in order.
    shown: RefCell<Shown<K, T, E, U>>,
    /// The queries attached to the cache, with the key and `enabled` they
    /// were attached with.
    attached: RefCell<Attached<K, T, E, U>>,
}

impl<K, T, E, U> Many<K, T, E, U>
where
    K: Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    U: PartialEq + 'static,
{
    /// Attaches the queries shown now and not before (or whose `enabled`
    /// changed), and detaches those no longer shown. The others are left
    /// alone, so changing the list doesn't refetch every query in it.
    fn sync(&self) {
        let shown: Vec<_> = self.shown.borrow().iter().map(|(c, _)| c.clone()).collect();
        let old = std::mem::take(&mut *self.attached.borrow_mut());
        let mut keep = Vec::new();
        for (cell, key, enabled) in old {
            let same = shown.iter().any(|c| Rc::ptr_eq(c, &cell))
                && cell.key_now() == key
                && cell.enabled() == enabled;
            if same {
                keep.push((cell, key, enabled));
            } else {
                cell.unmount();
            }
        }
        for cell in shown {
            if !keep.iter().any(|(c, _, _)| Rc::ptr_eq(c, &cell)) {
                cell.mount();
                let (key, enabled) = (cell.key_now(), cell.enabled());
                keep.push((cell, key, enabled));
            }
        }
        *self.attached.borrow_mut() = keep;
    }

    fn detach_all(&self) {
        for (cell, _, _) in self.attached.borrow_mut().drain(..) {
            cell.unmount();
        }
    }
}

/// Uses a list of queries whose length can change from render to render:
/// one per item of a list, say. Each works like [`use_query_with`]; a query
/// whose key was in the list before keeps its state, and only new keys are
/// fetched.
///
/// Combine the results with ordinary code; the component re-renders when
/// any of them changes.
///
/// ```ignore
/// let authors = use_queries(ids.iter().map(|id| author_options(*id)).collect());
/// let loaded = authors.iter().filter(|q| q.is_success()).count();
/// ```
pub fn use_queries<K, T, E, U>(list: Vec<QueryOptions<K, T, E, U>>) -> Vec<Query<U, E>>
where
    K: Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    U: PartialEq + 'static,
{
    let client = use_query_client();
    let (many, deps) = use_hook(|| {
        let many = Rc::new(Many {
            shown: RefCell::new(Vec::new()),
            attached: RefCell::new(Vec::new()),
        });
        let deps = Signal::new(Vec::<(QueryKey, bool)>::new());
        let m = many.clone();
        create_effect(move || {
            deps.with(|_| ());
            untrack(|| m.sync());
        });
        let m = many.clone();
        create_effect(move || {
            let m = m.clone();
            on_cleanup(move || m.detach_all());
        });
        (many, deps)
    });
    let mut old = std::mem::take(&mut *many.shown.borrow_mut());
    let mut now = Vec::with_capacity(list.len());
    for options in list {
        let reuse = old.iter().position(|(c, _)| c.key_now() == options.key);
        let (cell, query) = match reuse {
            Some(i) => {
                let (cell, query) = old.remove(i);
                cell.set_options(options);
                (cell, query)
            }
            None => {
                let cell = Rc::new(ObserverCell::new(client.clone(), options));
                let source: Rc<dyn Source<U, E>> = cell.clone();
                let query = Query {
                    version: cell.version,
                    source: Signal::new(source),
                };
                (cell, query)
            }
        };
        cell.record();
        now.push((cell, query));
    }
    let deps_now: Vec<(QueryKey, bool)> = now
        .iter()
        .map(|(c, _)| (c.key_now(), c.enabled()))
        .collect();
    let queries = now.iter().map(|(_, q)| *q).collect();
    *many.shown.borrow_mut() = now;
    if deps.with_peek(|d| *d != deps_now) {
        deps.set(deps_now);
    }
    queries
}
