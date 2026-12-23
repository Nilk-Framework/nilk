//! The query cache and the client that owns it.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use nilk::TaskHandle;
use serde::Serialize;

use crate::events::{CacheEvent, Callbacks};
use crate::key::QueryKey;
use crate::mutation::{MutationDefaults, MutationEntry};
use crate::options::{BoxFuture, Config, QueryDefaults, QueryOptions};

/// What a fetch is for: an infinite query fetches a page before or after
/// those it has, or refetches them all; a plain query always fetches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Refetch,
    Next,
    Previous,
}

pub(crate) type FetchFuture = BoxFuture<Result<Box<dyn Any + Send>, Box<dyn Any + Send>>>;

/// Starts one attempt of a query's fetch, and compares its data. Typed by
/// the query that last set it; the cache only sees `dyn Any`.
pub(crate) trait Fetcher {
    /// The attempt, given the data cached now; `None` if there's nothing
    /// to fetch (no next page).
    fn start(&self, current: Option<&dyn Any>, direction: Direction) -> Option<FetchFuture>;
    /// Whether two values of the data are equal (false if either isn't of
    /// this query's data type).
    fn same(&self, old: &dyn Any, new: &dyn Any) -> bool;
}

pub(crate) struct TypedFetcher<K, T, E> {
    pub(crate) key: K,
    pub(crate) fetch: Rc<dyn Fn(K) -> BoxFuture<Result<T, E>>>,
}

impl<K, T, E> Fetcher for TypedFetcher<K, T, E>
where
    K: Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
{
    fn start(&self, _: Option<&dyn Any>, _: Direction) -> Option<FetchFuture> {
        let future = (self.fetch)(self.key.clone());
        Some(Box::pin(async move {
            match future.await {
                Ok(data) => Ok(Box::new(data) as Box<dyn Any + Send>),
                Err(error) => Err(Box::new(error) as Box<dyn Any + Send>),
            }
        }))
    }

    fn same(&self, old: &dyn Any, new: &dyn Any) -> bool {
        match (old.downcast_ref::<T>(), new.downcast_ref::<T>()) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }
}

/// A component using a query ([`use_query`](crate::use_query)).
pub(crate) trait Observer {
    fn id(&self) -> u64;
    /// The entry changed: re-render if what the component sees did.
    fn changed(&self);
    fn enabled(&self) -> bool;
    fn stale_time(&self) -> Duration;
    /// The component's options, as resolved.
    fn config(&self) -> Config;
}

struct Fetch {
    id: u64,
    direction: Direction,
    /// The running attempt, or the wait before the next one.
    task: Option<TaskHandle>,
    /// Waiting for the network: no task runs until the device reconnects.
    paused: bool,
}

/// A query's refetch interval: the wait before the next refetch.
struct Interval {
    every: Duration,
    /// Tells this interval's ticks from those of one it replaced.
    id: u64,
    task: Option<TaskHandle>,
}

pub(crate) struct Entry {
    pub key: QueryKey,
    pub data: Option<Rc<dyn Any>>,
    pub data_updated_at: Option<Instant>,
    pub data_update_count: u32,
    pub error: Option<Rc<dyn Any>>,
    pub error_updated_at: Option<Instant>,
    pub error_update_count: u32,
    pub failure_count: u32,
    pub failure_reason: Option<Rc<dyn Any>>,
    pub invalidated: bool,
    fetch: Option<Fetch>,
    observers: Vec<Rc<dyn Observer>>,
    unobserved_since: Option<Instant>,
    fetcher: Option<Rc<dyn Fetcher>>,
    config: Config,
    interval: Option<Interval>,
}

impl Entry {
    fn new(key: QueryKey, config: Config, now: Instant) -> Entry {
        Entry {
            key,
            data: None,
            data_updated_at: None,
            data_update_count: 0,
            error: None,
            error_updated_at: None,
            error_update_count: 0,
            failure_count: 0,
            failure_reason: None,
            invalidated: false,
            fetch: None,
            observers: Vec::new(),
            unobserved_since: Some(now),
            fetcher: None,
            config,
            interval: None,
        }
    }

    /// A fetch is running (or waiting to retry), not paused.
    pub fn is_fetching(&self) -> bool {
        self.fetch.as_ref().is_some_and(|f| !f.paused)
    }

    /// A fetch waits for the network.
    pub fn is_paused(&self) -> bool {
        self.fetch.as_ref().is_some_and(|f| f.paused)
    }

    /// A fetch is running or paused: another one would be shared with it.
    pub fn has_fetch(&self) -> bool {
        self.fetch.is_some()
    }

    /// What the running fetch is for (none while paused).
    pub fn fetch_direction(&self) -> Option<Direction> {
        self.fetch
            .as_ref()
            .filter(|f| !f.paused)
            .map(|f| f.direction)
    }

    fn fetch_status(&self) -> FetchStatus {
        match &self.fetch {
            Some(f) if f.paused => FetchStatus::Paused,
            Some(_) => FetchStatus::Fetching,
            None => FetchStatus::Idle,
        }
    }

    /// Stale for a component that keeps data fresh for `stale_time`.
    pub fn is_stale_by_time(&self, stale_time: Duration, now: Instant) -> bool {
        if self.invalidated || self.data.is_none() {
            return true;
        }
        match self.data_updated_at {
            None => true,
            // An infinite stale time overflows: never stale by time.
            Some(at) => at.checked_add(stale_time).is_some_and(|end| now >= end),
        }
    }

    /// Stale for filters: by its components' stale times, or with none,
    /// only if invalidated or without data.
    fn is_stale(&self, now: Instant) -> bool {
        if self.invalidated || self.data.is_none() {
            return true;
        }
        self.observers
            .iter()
            .any(|o| self.is_stale_by_time(o.stale_time(), now))
    }

    fn is_active(&self) -> bool {
        self.observers.iter().any(|o| o.enabled())
    }

    fn status(&self) -> Status {
        if self.error.is_some() {
            Status::Error
        } else if self.data.is_some() {
            Status::Success
        } else {
            Status::Pending
        }
    }

    fn state(&self, now: Instant) -> QueryState {
        QueryState {
            key: self.key.clone(),
            status: self.status(),
            fetch_status: self.fetch_status(),
            data_updated_at: self.data_updated_at,
            error_updated_at: self.error_updated_at,
            failure_count: self.failure_count,
            is_invalidated: self.invalidated,
            is_stale: self.is_stale(now),
            is_active: self.is_active(),
            observers: self.observers.len(),
        }
    }
}

/// Whether a query has data, failed, or neither yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// No data and no error yet.
    Pending,
    /// The last fetch failed (data from before may still be there).
    Error,
    /// There is data.
    Success,
}

/// Whether a query's fetch is running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchStatus {
    /// A fetch (or the wait before a retry) is running.
    Fetching,
    /// A fetch waits for the device to come back online
    /// ([`NetworkMode`](crate::NetworkMode)).
    Paused,
    /// Nothing is running.
    Idle,
}

/// A query in the cache, as filters and [`QueryClient::get_query_state`]
/// see it.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryState {
    pub key: QueryKey,
    pub status: Status,
    pub fetch_status: FetchStatus,
    pub data_updated_at: Option<Instant>,
    pub error_updated_at: Option<Instant>,
    /// Failures of the current or last fetch (reset when a fetch starts).
    pub failure_count: u32,
    pub is_invalidated: bool,
    pub is_stale: bool,
    /// Whether an enabled component uses it.
    pub is_active: bool,
    /// How many components use it.
    pub observers: usize,
}

/// Which queries a [`QueryFilters`] matches by whether components use them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueryType {
    #[default]
    All,
    /// Used by an enabled component.
    Active,
    /// Not used by any enabled component.
    Inactive,
}

/// Which queries invalidation refetches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RefetchType {
    /// Those an enabled component uses (the default).
    #[default]
    Active,
    /// Those no enabled component uses.
    Inactive,
    /// All of them.
    All,
    /// None: they are only marked stale.
    None,
}

/// Which queries an operation applies to. All of them by default; each
/// method narrows it.
///
/// ```ignore
/// client.invalidate_queries(QueryFilters::key("notes").stale(true));
/// ```
#[derive(Clone, Default)]
pub struct QueryFilters {
    key: Option<QueryKey>,
    exact: bool,
    kind: QueryType,
    stale: Option<bool>,
    fetch_status: Option<FetchStatus>,
    predicate: Option<Predicate>,
}

impl QueryFilters {
    /// Every query.
    pub fn all() -> QueryFilters {
        QueryFilters::default()
    }

    /// Queries whose key starts with `prefix` ([`QueryKey::starts_with`]).
    pub fn key(prefix: impl Serialize) -> QueryFilters {
        QueryFilters {
            key: Some(QueryKey::new(prefix)),
            ..Default::default()
        }
    }

    /// The query whose key is `key`, exactly.
    pub fn exact(key: impl Serialize) -> QueryFilters {
        QueryFilters {
            key: Some(QueryKey::new(key)),
            exact: true,
            ..Default::default()
        }
    }

    /// Only active or inactive queries.
    pub fn kind(mut self, kind: QueryType) -> Self {
        self.kind = kind;
        self
    }

    /// Only stale (`true`) or fresh (`false`) queries.
    pub fn stale(mut self, stale: bool) -> Self {
        self.stale = Some(stale);
        self
    }

    /// Only queries fetching, or idle.
    pub fn fetch_status(mut self, status: FetchStatus) -> Self {
        self.fetch_status = Some(status);
        self
    }

    /// Only queries for which `f` returns true.
    pub fn predicate(mut self, f: impl Fn(&QueryState) -> bool + 'static) -> Self {
        self.predicate = Some(Rc::new(f));
        self
    }

    fn matches(&self, state: &QueryState) -> bool {
        if let Some(key) = &self.key {
            let ok = if self.exact {
                state.key == *key
            } else {
                state.key.starts_with(key)
            };
            if !ok {
                return false;
            }
        }
        let kind_ok = match self.kind {
            QueryType::All => true,
            QueryType::Active => state.is_active,
            QueryType::Inactive => !state.is_active,
        };
        kind_ok
            && self.stale.is_none_or(|s| s == state.is_stale)
            && self.fetch_status.is_none_or(|f| f == state.fetch_status)
            && self.predicate.as_ref().is_none_or(|p| p(state))
    }
}

impl<K: Serialize> From<K> for QueryFilters {
    /// Queries whose key starts with this one.
    fn from(prefix: K) -> QueryFilters {
        QueryFilters::key(prefix)
    }
}

type Predicate = Rc<dyn Fn(&QueryState) -> bool>;
type Listener = Rc<dyn Fn()>;

pub(crate) struct Inner {
    cache: RefCell<HashMap<QueryKey, Entry>>,
    defaults: RefCell<QueryDefaults>,
    key_defaults: RefCell<Vec<(QueryKey, QueryDefaults)>>,
    clock: Rc<dyn Fn() -> Instant>,
    next_id: Cell<u64>,
    /// Told of every change to a query or mutation (the counting hooks).
    listeners: RefCell<Vec<(u64, Listener)>>,
    pub(crate) mutations: RefCell<Vec<MutationEntry>>,
    pub(crate) mutation_defaults: RefCell<MutationDefaults>,
    pub(crate) mutation_key_defaults: RefCell<Vec<(QueryKey, MutationDefaults)>>,
    pub(crate) callbacks: RefCell<Callbacks>,
    /// Whether the device is online, as last told.
    online: Cell<bool>,
    /// Whether the app is in the foreground, as last told.
    focused: Cell<bool>,
}

/// The cache of queries, and what fetches, refetches and invalidates them.
///
/// Make one at the root of the app and provide it with
/// [`provide_query_client`](crate::provide_query_client); components get it
/// with [`use_query_client`](crate::use_query_client). It's a cheap handle
/// (`Clone`), and lives on the UI thread.
///
/// ```ignore
/// provide_query_client(use_hook(|| {
///     QueryClient::new().default_options(QueryDefaults::new().stale_time(Duration::from_secs(30)))
/// }));
/// ```
#[derive(Clone)]
pub struct QueryClient(pub(crate) Rc<Inner>);

impl Default for QueryClient {
    fn default() -> Self {
        QueryClient::new()
    }
}

impl QueryClient {
    /// An empty cache, with the default options.
    pub fn new() -> QueryClient {
        QueryClient::with_clock(Instant::now)
    }

    /// An empty cache whose idea of the time comes from `now`, for tests
    /// (see [`TestClock`](crate::testing::TestClock)). Retry delays still
    /// wait real time.
    pub fn with_clock(now: impl Fn() -> Instant + 'static) -> QueryClient {
        QueryClient(Rc::new(Inner {
            cache: RefCell::new(HashMap::new()),
            defaults: RefCell::new(QueryDefaults::default()),
            key_defaults: RefCell::new(Vec::new()),
            clock: Rc::new(now),
            next_id: Cell::new(1),
            listeners: RefCell::new(Vec::new()),
            mutations: RefCell::new(Vec::new()),
            mutation_defaults: RefCell::new(MutationDefaults::default()),
            mutation_key_defaults: RefCell::new(Vec::new()),
            callbacks: RefCell::new(Callbacks::default()),
            online: Cell::new(true),
            focused: Cell::new(true),
        }))
    }

    /// Sets the options every query starts from.
    pub fn default_options(self, defaults: QueryDefaults) -> Self {
        self.set_default_options(defaults);
        self
    }

    /// Sets the options every query starts from.
    pub fn set_default_options(&self, defaults: QueryDefaults) {
        *self.0.defaults.borrow_mut() = defaults;
    }

    /// Options for queries whose key starts with `prefix`, between the
    /// client's defaults and a query's own options. When several prefixes
    /// match, those set later win.
    pub fn set_query_defaults(&self, prefix: impl Serialize, defaults: QueryDefaults) {
        let prefix = QueryKey::new(prefix);
        let mut all = self.0.key_defaults.borrow_mut();
        all.retain(|(k, _)| *k != prefix);
        all.push((prefix, defaults));
    }

    /// The time, by the client's clock.
    pub(crate) fn now(&self) -> Instant {
        (self.0.clock)()
    }

    pub(crate) fn next_id(&self) -> u64 {
        let id = self.0.next_id.get();
        self.0.next_id.set(id + 1);
        id
    }

    pub(crate) fn config_for(&self, key: &QueryKey, own: &QueryDefaults) -> Config {
        let mut below = self.0.defaults.borrow().clone();
        for (prefix, defaults) in self.0.key_defaults.borrow().iter() {
            if key.starts_with(prefix) {
                below = defaults.or(&below);
            }
        }
        own.or(&below).resolve()
    }

    /// Makes sure the cache has an entry for `options`, and gives it their
    /// fetch function and options. Returns the options as resolved.
    pub(crate) fn ensure<K, T, E, U>(&self, options: &QueryOptions<K, T, E, U>) -> Config
    where
        K: Clone + 'static,
        T: PartialEq + Send + 'static,
        E: Send + 'static,
    {
        self.sweep();
        let config = self.config_for(&options.key, &options.defaults);
        let fetcher = (options.fetcher)(&options.key_value);
        let now = self.now();
        let added = {
            let mut cache = self.0.cache.borrow_mut();
            let mut added = false;
            let entry = cache.entry(options.key.clone()).or_insert_with(|| {
                added = true;
                let mut e = Entry::new(options.key.clone(), config.clone(), now);
                if let Some((data, at)) = &options.initial_data {
                    e.data = Some(data.clone() as Rc<dyn Any>);
                    e.data_updated_at = Some(at.unwrap_or(now));
                }
                e
            });
            entry.fetcher = Some(fetcher);
            entry.config = config.clone();
            added
        };
        if added {
            self.emit(CacheEvent::QueryAdded(options.key.clone()));
        }
        config
    }

    pub(crate) fn with_entry<R>(&self, key: &QueryKey, f: impl FnOnce(&Entry) -> R) -> Option<R> {
        self.0.cache.borrow().get(key).map(f)
    }

    pub(crate) fn attach(&self, key: &QueryKey, observer: Rc<dyn Observer>) {
        if let Some(e) = self.0.cache.borrow_mut().get_mut(key) {
            e.observers.retain(|o| o.id() != observer.id());
            e.observers.push(observer);
            e.unobserved_since = None;
        }
        self.sync_interval(key);
    }

    pub(crate) fn detach(&self, key: &QueryKey, id: u64) {
        let now = self.now();
        if let Some(e) = self.0.cache.borrow_mut().get_mut(key) {
            e.observers.retain(|o| o.id() != id);
            if e.observers.is_empty() {
                e.unobserved_since = Some(now);
            }
        }
        self.sync_interval(key);
        self.sweep();
    }

    /// Starts fetching `key`. If it's already fetching, either leaves that
    /// fetch (`restart` false: requests are shared) or cancels it and
    /// starts again. Returns whether a fetch is running now.
    pub(crate) fn fetch(&self, key: &QueryKey, restart: bool) -> bool {
        self.fetch_in(key, restart, Direction::Refetch)
    }

    /// Fetches the page after (or before) those an infinite query has,
    /// unless a fetch is already running. Returns whether it started one.
    pub(crate) fn fetch_page(&self, key: &QueryKey, direction: Direction) -> bool {
        if self.with_entry(key, Entry::has_fetch).unwrap_or(true) {
            return false;
        }
        self.fetch_in(key, false, direction)
    }

    fn fetch_in(&self, key: &QueryKey, restart: bool, direction: Direction) -> bool {
        let id = self.next_id();
        let cancelled = {
            let mut cache = self.0.cache.borrow_mut();
            let Some(e) = cache.get_mut(key) else {
                return false;
            };
            if e.fetcher.is_none() {
                return false;
            }
            if e.fetch.is_some() && !restart {
                return true;
            }
            let old = e.fetch.replace(Fetch {
                id,
                direction,
                task: None,
                paused: false,
            });
            e.failure_count = 0;
            e.failure_reason = None;
            old.and_then(|f| f.task)
        };
        if let Some(task) = cancelled {
            task.cancel();
        }
        self.notify(key);
        self.attempt(key, id);
        true
    }

    /// Runs one attempt of fetch `id` of `key`, or pauses the fetch if
    /// its network mode says to wait for the network.
    fn attempt(&self, key: &QueryKey, id: u64) {
        let online = self.is_online();
        let paused = {
            let mut cache = self.0.cache.borrow_mut();
            let Some(e) = cache.get_mut(key) else {
                return;
            };
            let first = e.failure_count == 0;
            let may_run = e.config.network_mode.may_run(online, first);
            let Some(f) = e.fetch.as_mut().filter(|f| f.id == id) else {
                return;
            };
            f.paused = !may_run;
            f.paused
        };
        if paused {
            self.notify(key);
            return;
        }
        let found = self.with_entry(key, |e| {
            let fetch = e.fetch.as_ref().filter(|f| f.id == id)?;
            Some((e.fetcher.clone()?, fetch.direction, e.data.clone()))
        });
        let Some(Some((fetcher, direction, data))) = found else {
            return;
        };
        let Some(future) = fetcher.start(data.as_deref(), direction) else {
            // Nothing to fetch (no next page): the fetch is over.
            let ended = {
                let mut cache = self.0.cache.borrow_mut();
                match cache.get_mut(key) {
                    Some(e) if e.fetch.as_ref().map(|f| f.id) == Some(id) => {
                        e.fetch = None;
                        true
                    }
                    _ => false,
                }
            };
            if ended {
                self.notify(key);
            }
            return;
        };
        let client = self.clone();
        let k = key.clone();
        let task = nilk::detached(|| {
            nilk::spawn_then(future, move |result| client.settle(&k, id, result))
        });
        self.set_task(key, id, task);
    }

    fn set_task(&self, key: &QueryKey, id: u64, task: TaskHandle) {
        let stale = {
            let mut cache = self.0.cache.borrow_mut();
            match cache
                .get_mut(key)
                .and_then(|e| e.fetch.as_mut())
                .filter(|f| f.id == id)
            {
                Some(f) => {
                    f.task = Some(task);
                    false
                }
                None => true,
            }
        };
        if stale {
            task.cancel();
        }
    }

    /// The result of an attempt of fetch `id` of `key`.
    fn settle(
        &self,
        key: &QueryKey,
        id: u64,
        result: Result<Box<dyn Any + Send>, Box<dyn Any + Send>>,
    ) {
        let now = self.now();
        // The outcome, once there are no more retries.
        let mut outcome: Option<Result<Rc<dyn Any>, Rc<dyn Any>>> = None;
        let retry_in = {
            let mut cache = self.0.cache.borrow_mut();
            let Some(e) = cache.get_mut(key) else {
                return;
            };
            if e.fetch.as_ref().map(|f| f.id) != Some(id) {
                return;
            }
            match result {
                Ok(data) => {
                    let data: Rc<dyn Any + Send> = Rc::from(data);
                    let data: Rc<dyn Any> = data;
                    let same = match (&e.data, &e.fetcher) {
                        (Some(old), Some(f)) => f.same(&**old, &*data),
                        _ => false,
                    };
                    if !same {
                        // The old value is dropped after the borrow ends.
                        let _old = e.data.replace(data);
                    }
                    e.data_updated_at = Some(now);
                    e.data_update_count += 1;
                    e.error = None;
                    e.failure_count = 0;
                    e.failure_reason = None;
                    e.invalidated = false;
                    e.fetch = None;
                    outcome = e.data.clone().map(Ok);
                    None
                }
                Err(error) => {
                    let error: Rc<dyn Any + Send> = Rc::from(error);
                    let error: Rc<dyn Any> = error;
                    let failures = e.failure_count;
                    e.failure_count += 1;
                    e.failure_reason = Some(error.clone());
                    if e.config.retry.should_retry(failures, &*error) {
                        Some(e.config.retry_delay.delay(failures))
                    } else {
                        outcome = Some(Err(error.clone()));
                        e.error = Some(error);
                        e.error_updated_at = Some(now);
                        e.error_update_count += 1;
                        e.fetch = None;
                        None
                    }
                }
            }
        };
        if let Some(delay) = retry_in {
            let client = self.clone();
            let k = key.clone();
            let task = nilk::detached(|| {
                nilk::spawn_then(nilk::task::sleep(delay), move |()| client.attempt(&k, id))
            });
            self.set_task(key, id, task);
        }
        self.notify(key);
        if let Some(outcome) = &outcome {
            let result = outcome.as_ref().map(|d| &**d).map_err(|e| &**e);
            self.query_callbacks(key, result);
        }
        self.sweep();
    }

    /// Tells the components using `key`, and the fetch counters, that it
    /// changed.
    pub(crate) fn notify(&self, key: &QueryKey) {
        let observers = self.with_entry(key, |e| e.observers.clone());
        for o in observers.into_iter().flatten() {
            o.changed();
        }
        self.notify_listeners();
        self.emit(CacheEvent::QueryUpdated(key.clone()));
    }

    /// Tells the counting hooks that something changed.
    pub(crate) fn notify_listeners(&self) {
        let listeners: Vec<_> = self
            .0
            .listeners
            .borrow()
            .iter()
            .map(|(_, f)| f.clone())
            .collect();
        for f in listeners {
            f();
        }
    }

    pub(crate) fn add_listener(&self, id: u64, f: Rc<dyn Fn()>) {
        self.0.listeners.borrow_mut().push((id, f));
    }

    pub(crate) fn remove_listener(&self, id: u64) {
        self.0.listeners.borrow_mut().retain(|(i, _)| *i != id);
    }

    /// Drops the queries no component has used for their `gc_time`, and
    /// the finished mutations no component shows. Run by every cache
    /// operation rather than a timer per query, so no task is left waiting
    /// (which would keep `TestApp::settle` from returning).
    pub(crate) fn sweep(&self) {
        let now = self.now();
        let removed: Vec<Entry> = {
            let mut cache = self.0.cache.borrow_mut();
            let expired: Vec<QueryKey> = cache
                .values()
                .filter(|e| {
                    e.observers.is_empty()
                        && e.fetch.is_none()
                        && e.unobserved_since.is_some_and(|since| {
                            since
                                .checked_add(e.config.gc_time)
                                .is_some_and(|end| now >= end)
                        })
                })
                .map(|e| e.key.clone())
                .collect();
            expired.iter().filter_map(|k| cache.remove(k)).collect()
        };
        for e in &removed {
            self.emit(CacheEvent::QueryRemoved(e.key.clone()));
        }
        // Data is dropped here, with the cache free again.
        drop(removed);
        self.sweep_mutations();
    }

    fn matching(&self, filters: &QueryFilters) -> Vec<QueryKey> {
        self.sweep();
        let now = self.now();
        self.0
            .cache
            .borrow()
            .values()
            .filter(|e| filters.matches(&e.state(now)))
            .map(|e| e.key.clone())
            .collect()
    }

    // -----------------------------------------------------------------------
    // Reading and writing data

    /// The data cached for `key`, if any.
    ///
    /// # Panics
    ///
    /// If the data cached for `key` isn't a `T`.
    pub fn get_query_data<T: Clone + 'static>(&self, key: impl Serialize) -> Option<T> {
        let key = QueryKey::new(key);
        self.with_entry(&key, |e| e.data.clone())
            .flatten()
            .map(|d| downcast::<T>(&key, d).as_ref().clone())
    }

    /// Puts `data` in the cache for `key`, as if it had just been fetched,
    /// and shows it in the components using it. Use it with the response
    /// of a mutation, or for an optimistic update.
    ///
    /// # Panics
    ///
    /// If other data cached for `key` isn't a `T`.
    pub fn set_query_data<T: PartialEq + 'static>(&self, key: impl Serialize, data: T) {
        self.update_query_data(key, |_: Option<&T>| Some(data));
    }

    /// Replaces the data cached for `key` by what `f` makes from it. If
    /// `f` returns `None`, nothing changes.
    ///
    /// # Panics
    ///
    /// If the data cached for `key` isn't a `T`.
    pub fn update_query_data<T: PartialEq + 'static>(
        &self,
        key: impl Serialize,
        f: impl FnOnce(Option<&T>) -> Option<T>,
    ) {
        let key = QueryKey::new(key);
        let old = self.with_entry(&key, |e| e.data.clone()).flatten();
        let old = old.map(|d| downcast::<T>(&key, d));
        let Some(new) = f(old.as_deref()) else {
            return;
        };
        let now = self.now();
        let mut added = false;
        let replaced = {
            let mut cache = self.0.cache.borrow_mut();
            let entry = cache.entry(key.clone()).or_insert_with(|| {
                added = true;
                let config = self.config_for(&key, &QueryDefaults::default());
                Entry::new(key.clone(), config, now)
            });
            let replaced = if old.as_deref() == Some(&new) {
                None
            } else {
                entry.data.replace(Rc::new(new) as Rc<dyn Any>)
            };
            entry.data_updated_at = Some(now);
            entry.data_update_count += 1;
            entry.error = None;
            entry.invalidated = false;
            replaced
        };
        drop((replaced, old));
        if added {
            self.emit(CacheEvent::QueryAdded(key.clone()));
        }
        self.notify(&key);
    }

    /// The state of the query for `key`, if the cache has it.
    pub fn get_query_state(&self, key: impl Serialize) -> Option<QueryState> {
        let now = self.now();
        self.with_entry(&QueryKey::new(key), |e| e.state(now))
    }

    /// The state of every query `filters` match.
    pub fn queries(&self, filters: impl Into<QueryFilters>) -> Vec<QueryState> {
        let filters = filters.into();
        let now = self.now();
        let mut all: Vec<QueryState> = self
            .0
            .cache
            .borrow()
            .values()
            .map(|e| e.state(now))
            .filter(|s| filters.matches(s))
            .collect();
        all.sort_by_key(|s| s.key.to_string());
        all
    }

    /// Fetches a query into the cache unless its data is fresh, without a
    /// component using it: call it before navigating to the screen that
    /// shows it, or when a row is pressed. The data stays for the query's
    /// `gc_time` if nothing uses it.
    pub fn prefetch_query<K, T, E, U>(&self, options: QueryOptions<K, T, E, U>)
    where
        K: Clone + 'static,
        T: PartialEq + Send + 'static,
        E: Send + 'static,
    {
        let config = self.ensure(&options);
        let now = self.now();
        let stale = self
            .with_entry(&options.key, |e| {
                !e.has_fetch() && e.is_stale_by_time(config.stale_time, now)
            })
            .unwrap_or(false);
        if stale {
            self.fetch(&options.key, false);
        }
    }

    // -----------------------------------------------------------------------
    // Many queries at once

    /// Marks the queries whose key starts with `prefix` stale, and
    /// refetches those in use. Call it after a mutation changed them.
    pub fn invalidate(&self, prefix: impl Serialize) {
        self.invalidate_queries(QueryFilters::key(prefix));
    }

    /// Marks the queries `filters` match stale, and refetches those an
    /// enabled component uses.
    pub fn invalidate_queries(&self, filters: impl Into<QueryFilters>) {
        self.invalidate_queries_with(filters, RefetchType::Active);
    }

    /// Marks the queries `filters` match stale, and refetches those
    /// `refetch` says.
    pub fn invalidate_queries_with(&self, filters: impl Into<QueryFilters>, refetch: RefetchType) {
        let keys = self.matching(&filters.into());
        for key in &keys {
            if let Some(e) = self.0.cache.borrow_mut().get_mut(key) {
                e.invalidated = true;
            }
            self.notify(key);
        }
        for key in &keys {
            let active = self.with_entry(key, Entry::is_active).unwrap_or(false);
            let go = match refetch {
                RefetchType::Active => active,
                RefetchType::Inactive => !active,
                RefetchType::All => true,
                RefetchType::None => false,
            };
            if go {
                self.fetch(key, true);
            }
        }
    }

    /// Refetches the queries `filters` match, cancelling fetches already
    /// running for them.
    pub fn refetch_queries(&self, filters: impl Into<QueryFilters>) {
        for key in self.matching(&filters.into()) {
            self.fetch(&key, true);
        }
    }

    /// Cancels the fetches running for the queries `filters` match. Their
    /// data and error stay as they were.
    pub fn cancel_queries(&self, filters: impl Into<QueryFilters>) {
        for key in self.matching(&filters.into()) {
            let task = self
                .0
                .cache
                .borrow_mut()
                .get_mut(&key)
                .and_then(|e| e.fetch.take())
                .and_then(|f| f.task);
            if let Some(task) = task {
                task.cancel();
            }
            self.notify(&key);
        }
    }

    /// Drops the queries `filters` match from the cache. A query a
    /// component still uses is cleared instead (like
    /// [`reset_queries`](Self::reset_queries), without refetching), and
    /// stays.
    pub fn remove_queries(&self, filters: impl Into<QueryFilters>) {
        for key in self.matching(&filters.into()) {
            let used = self
                .with_entry(&key, |e| !e.observers.is_empty())
                .unwrap_or(false);
            if used {
                self.clear_entry(&key);
                self.notify(&key);
            } else {
                let removed = self.0.cache.borrow_mut().remove(&key);
                if let Some(task) = removed.as_ref().and_then(|e| e.fetch.as_ref()?.task) {
                    task.cancel();
                }
                if let Some(task) = removed.as_ref().and_then(|e| e.interval.as_ref()?.task) {
                    task.cancel();
                }
                let was_there = removed.is_some();
                drop(removed);
                self.notify(&key);
                if was_there {
                    self.emit(CacheEvent::QueryRemoved(key.clone()));
                }
            }
        }
    }

    /// Clears the queries `filters` match back to having no data, and
    /// refetches those an enabled component uses.
    pub fn reset_queries(&self, filters: impl Into<QueryFilters>) {
        let keys = self.matching(&filters.into());
        for key in &keys {
            self.clear_entry(key);
            self.notify(key);
        }
        for key in &keys {
            if self.with_entry(key, Entry::is_active).unwrap_or(false) {
                self.fetch(key, true);
            }
        }
    }

    fn clear_entry(&self, key: &QueryKey) {
        let (task, data) = {
            let mut cache = self.0.cache.borrow_mut();
            let Some(e) = cache.get_mut(key) else {
                return;
            };
            let task = e.fetch.take().and_then(|f| f.task);
            e.data_updated_at = None;
            e.data_update_count = 0;
            e.error_updated_at = None;
            e.error_update_count = 0;
            e.failure_count = 0;
            e.failure_reason = None;
            e.invalidated = false;
            (task, (e.data.take(), e.error.take()))
        };
        if let Some(task) = task {
            task.cancel();
        }
        drop(data);
    }

    /// How many of the queries `filters` match are fetching.
    pub fn is_fetching(&self, filters: impl Into<QueryFilters>) -> usize {
        let filters = filters.into();
        let now = self.now();
        self.0
            .cache
            .borrow()
            .values()
            .filter(|e| e.is_fetching())
            .filter(|e| filters.matches(&e.state(now)))
            .count()
    }

    // -----------------------------------------------------------------------
    // Focus, network and intervals

    /// Whether the client thinks the device is online.
    pub fn is_online(&self) -> bool {
        self.0.online.get()
    }

    /// Tells the client whether the device is online.
    /// [`provide_query_client`](crate::provide_query_client) does it from
    /// [`nilk_network`]; call it in tests, or to follow another source.
    ///
    /// Coming back online resumes the paused fetches and mutations, oldest
    /// first, then refetches the queries components use, as their
    /// [`refetch_on_reconnect`](crate::QueryDefaults::refetch_on_reconnect)
    /// says.
    pub fn set_online(&self, online: bool) {
        if self.0.online.replace(online) == online {
            return;
        }
        log::debug!("nilk-query: {}", if online { "online" } else { "offline" });
        if !online {
            return;
        }
        let paused: Vec<(QueryKey, u64)> = self
            .0
            .cache
            .borrow()
            .values()
            .filter_map(|e| {
                let f = e.fetch.as_ref().filter(|f| f.paused)?;
                Some((e.key.clone(), f.id))
            })
            .collect();
        for (key, id) in paused {
            self.attempt(&key, id);
        }
        self.resume_mutations();
        self.refetch_observed(|c| c.refetch_on_reconnect);
    }

    /// Whether the client thinks the app is in the foreground.
    pub fn is_focused(&self) -> bool {
        self.0.focused.get()
    }

    /// Tells the client whether the app is in the foreground.
    /// [`provide_query_client`](crate::provide_query_client) does it from
    /// [`use_app_state`](nilk::use_app_state): false in
    /// [`AppState::Background`](nilk::AppState::Background), true when the
    /// app is active again. Call it in tests, or to follow another source.
    ///
    /// Coming to the foreground refetches the queries components use, as
    /// their [`refetch_on_foreground`](crate::QueryDefaults::refetch_on_foreground)
    /// says. Refetch intervals stop in the background, unless
    /// [`refetch_interval_in_background`](crate::QueryDefaults::refetch_interval_in_background).
    pub fn set_focused(&self, focused: bool) {
        if self.0.focused.replace(focused) == focused {
            return;
        }
        if focused {
            self.refetch_observed(|c| c.refetch_on_foreground);
        }
        let keys: Vec<QueryKey> = self.0.cache.borrow().keys().cloned().collect();
        for key in keys {
            self.sync_interval(&key);
        }
    }

    /// Refetches the queries an enabled component uses whose setting,
    /// `which` of the component's options, asks for it.
    fn refetch_observed(&self, which: impl Fn(&Config) -> crate::options::Refetch) {
        let now = self.now();
        let keys: Vec<QueryKey> = self
            .0
            .cache
            .borrow()
            .values()
            .filter(|e| !e.has_fetch())
            .filter(|e| {
                e.observers.iter().filter(|o| o.enabled()).any(|o| {
                    let config = o.config();
                    which(&config).wants(e.is_stale_by_time(config.stale_time, now))
                })
            })
            .map(|e| e.key.clone())
            .collect();
        for key in keys {
            self.fetch(&key, false);
        }
    }

    /// Starts, changes or stops the refetch interval of `key`, for the
    /// components using it now and whether the app is in the foreground.
    pub(crate) fn sync_interval(&self, key: &QueryKey) {
        let focused = self.is_focused();
        let (stop, start) = {
            let mut cache = self.0.cache.borrow_mut();
            let Some(e) = cache.get_mut(key) else {
                return;
            };
            let every = e
                .observers
                .iter()
                .filter(|o| o.enabled())
                .map(|o| o.config())
                .filter(|c| focused || c.refetch_interval_in_background)
                .filter_map(|c| c.refetch_interval)
                .min();
            if e.interval.as_ref().map(|i| i.every) == every {
                return;
            }
            let stop = e.interval.take().and_then(|i| i.task);
            let start = every.map(|every| {
                let id = self.next_id();
                e.interval = Some(Interval {
                    every,
                    id,
                    task: None,
                });
                (every, id)
            });
            (stop, start)
        };
        if let Some(task) = stop {
            task.cancel();
        }
        if let Some((every, id)) = start {
            self.wait_interval(key, every, id);
        }
    }

    fn wait_interval(&self, key: &QueryKey, every: Duration, id: u64) {
        let client = self.clone();
        let k = key.clone();
        let task = nilk::detached(|| {
            nilk::spawn_then(nilk::task::sleep(every), move |()| {
                client.interval_tick(&k, id)
            })
        });
        let stale = {
            let mut cache = self.0.cache.borrow_mut();
            match cache
                .get_mut(key)
                .and_then(|e| e.interval.as_mut())
                .filter(|i| i.id == id)
            {
                Some(i) => {
                    i.task = Some(task);
                    false
                }
                None => true,
            }
        };
        if stale {
            task.cancel();
        }
    }

    fn interval_tick(&self, key: &QueryKey, id: u64) {
        let every = self
            .with_entry(key, |e| {
                e.interval.as_ref().filter(|i| i.id == id).map(|i| i.every)
            })
            .flatten();
        let Some(every) = every else {
            return;
        };
        // A fetch already running (or paused) counts as this refetch.
        self.fetch(key, false);
        self.wait_interval(key, every, id);
    }

    /// Empties the cache: on logout, say. Running fetches are cancelled;
    /// components using a query show it as pending until they fetch again.
    /// Finished mutations are forgotten too; those still running carry on.
    pub fn clear(&self) {
        let all: Vec<QueryKey> = self.0.cache.borrow().keys().cloned().collect();
        self.remove_queries(QueryFilters::all());
        for key in all {
            self.notify(&key);
        }
        self.clear_mutations();
    }
}

/// `data` as a `T`, or a panic naming the key.
pub(crate) fn downcast<T: 'static>(key: &QueryKey, data: Rc<dyn Any>) -> Rc<T> {
    data.downcast::<T>().unwrap_or_else(|_| {
        panic!(
            "the data cached for query {key} is not a {}; \
             two queries with this key return different types",
            std::any::type_name::<T>()
        )
    })
}

impl Serialize for QueryKey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.parts().serialize(s)
    }
}
