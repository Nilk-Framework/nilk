//! Query options and client defaults.

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::client::{Fetcher, TypedFetcher};
use crate::key::QueryKey;

/// A duration that never ends: a `stale_time` of `INFINITY` keeps data
/// fresh until it is invalidated, a `gc_time` of `INFINITY` keeps unused
/// data forever.
pub const INFINITY: Duration = Duration::MAX;

/// Decides a retry from the failures so far and the error.
pub type RetryFn = Rc<dyn Fn(u32, &dyn Any) -> bool>;

/// How many times a failed fetch is tried again.
#[derive(Clone)]
pub enum Retry {
    /// Never: the first failure is the query's error.
    Never,
    /// Up to this many more times (the default is 3, so 4 attempts).
    Count(u32),
    /// When the function returns true. It is given the number of failures
    /// before this one (0 for the first) and the error, as `&dyn Any`; see
    /// [`Retry::when`] for a typed version.
    If(RetryFn),
}

impl Retry {
    /// Retries while `f(failures_so_far, &error)` returns true. An error of
    /// another type than `E` is not retried.
    ///
    /// ```ignore
    /// // Don't retry a 404, but retry anything else twice.
    /// Retry::when(|n, e: &nilk_http::Error| e.status != Some(404) && n < 2)
    /// ```
    pub fn when<E: 'static>(f: impl Fn(u32, &E) -> bool + 'static) -> Retry {
        Retry::If(Rc::new(move |n, e| {
            e.downcast_ref::<E>().is_some_and(|e| f(n, e))
        }))
    }

    /// Whether to retry after `failures` earlier failures and this `error`.
    pub fn should_retry(&self, failures: u32, error: &dyn Any) -> bool {
        match self {
            Retry::Never => false,
            Retry::Count(n) => failures < *n,
            Retry::If(f) => f(failures, error),
        }
    }
}

impl fmt::Debug for Retry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Retry::Never => f.write_str("Never"),
            Retry::Count(n) => write!(f, "Count({n})"),
            Retry::If(_) => f.write_str("If(..)"),
        }
    }
}

/// How long to wait before trying a failed fetch again.
#[derive(Clone)]
pub enum RetryDelay {
    /// `base` doubled for each failure so far, at most `max`. The default
    /// is 1 s, 2 s, 4 s, .. up to 30 s.
    Exponential { base: Duration, max: Duration },
    /// The same delay every time.
    Fixed(Duration),
    /// The delay for the given number of failures so far (0 for the first).
    Fn(Rc<dyn Fn(u32) -> Duration>),
}

impl RetryDelay {
    /// The wait after `failures` earlier failures (0 for the first).
    pub fn delay(&self, failures: u32) -> Duration {
        match self {
            RetryDelay::Exponential { base, max } => base
                .checked_mul(2u32.saturating_pow(failures))
                .map_or(*max, |d| d.min(*max)),
            RetryDelay::Fixed(d) => *d,
            RetryDelay::Fn(f) => f(failures),
        }
    }
}

impl fmt::Debug for RetryDelay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RetryDelay::Exponential { base, max } => f
                .debug_struct("Exponential")
                .field("base", base)
                .field("max", max)
                .finish(),
            RetryDelay::Fixed(d) => write!(f, "Fixed({d:?})"),
            RetryDelay::Fn(_) => f.write_str("Fn(..)"),
        }
    }
}

/// Whether a query fetches when something happens: a component starts
/// using it ([`refetch_on_mount`](QueryDefaults::refetch_on_mount)), the
/// app comes back to the foreground
/// ([`refetch_on_foreground`](QueryDefaults::refetch_on_foreground)) or
/// the device reconnects
/// ([`refetch_on_reconnect`](QueryDefaults::refetch_on_reconnect)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refetch {
    /// Every time, even if the data is fresh.
    Always,
    /// When the data is stale (the default).
    IfStale,
    /// Never (on mount: only if there is no data yet).
    Never,
}

/// The name of [`Refetch`] before foreground and reconnect refetches.
pub type RefetchOnMount = Refetch;

/// Whether fetches wait for the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetworkMode {
    /// Offline, a fetch doesn't start and a retry doesn't run: the query
    /// is paused ([`FetchStatus::Paused`](crate::FetchStatus::Paused)) and
    /// carries on when the device reconnects. The default.
    #[default]
    Online,
    /// Fetch whether online or not: for a fetch that doesn't need the
    /// network (local storage, a plugin), or a server on the local
    /// network.
    Always,
    /// Try once even offline (a service with its own offline cache may
    /// answer), but pause the retries until the device reconnects.
    OfflineFirst,
}

impl NetworkMode {
    /// Whether an attempt may run now: the first one (`first`) or a retry.
    pub(crate) fn may_run(self, online: bool, first: bool) -> bool {
        match self {
            NetworkMode::Online => online,
            NetworkMode::Always => true,
            NetworkMode::OfflineFirst => online || first,
        }
    }
}

impl Refetch {
    /// Whether to refetch, given whether the data is stale.
    pub(crate) fn wants(self, stale: bool) -> bool {
        match self {
            Refetch::Always => true,
            Refetch::IfStale => stale,
            Refetch::Never => false,
        }
    }
}

/// Options shared by many queries: the client's defaults
/// ([`QueryClient::default_options`](crate::QueryClient::default_options)),
/// defaults for keys with a prefix
/// ([`QueryClient::set_query_defaults`](crate::QueryClient::set_query_defaults)),
/// and the untyped part of one query's options. A field left `None` comes
/// from the level below.
#[derive(Clone, Debug, Default)]
pub struct QueryDefaults {
    pub stale_time: Option<Duration>,
    pub gc_time: Option<Duration>,
    pub retry: Option<Retry>,
    pub retry_delay: Option<RetryDelay>,
    pub refetch_on_mount: Option<Refetch>,
    pub refetch_on_foreground: Option<Refetch>,
    pub refetch_on_reconnect: Option<Refetch>,
    pub refetch_interval: Option<Duration>,
    pub refetch_interval_in_background: Option<bool>,
    pub network_mode: Option<NetworkMode>,
}

impl QueryDefaults {
    pub fn new() -> QueryDefaults {
        QueryDefaults::default()
    }

    /// How long data stays fresh after it is fetched (default 0: stale at
    /// once). Fresh data isn't refetched when a component mounts.
    pub fn stale_time(mut self, d: Duration) -> Self {
        self.stale_time = Some(d);
        self
    }

    /// How long data no component uses stays in the cache (default 5
    /// minutes). It is dropped by the first cache operation after that
    /// (a component mounting or unmounting, a fetch finishing, an
    /// invalidation, ..).
    pub fn gc_time(mut self, d: Duration) -> Self {
        self.gc_time = Some(d);
        self
    }

    /// How a failed fetch is retried (default [`Retry::Count`]`(3)`).
    pub fn retry(mut self, r: Retry) -> Self {
        self.retry = Some(r);
        self
    }

    /// How long to wait between retries (default exponential, 1 s to 30 s).
    pub fn retry_delay(mut self, d: RetryDelay) -> Self {
        self.retry_delay = Some(d);
        self
    }

    /// Whether to fetch when a component starts using the query (default
    /// [`Refetch::IfStale`]).
    pub fn refetch_on_mount(mut self, r: Refetch) -> Self {
        self.refetch_on_mount = Some(r);
        self
    }

    /// Whether the queries components use refetch when the app comes back
    /// from the background, so the user doesn't see data from before they
    /// left (default [`Refetch::IfStale`]). A system dialog over the app
    /// (a permission prompt, Face ID) doesn't count.
    pub fn refetch_on_foreground(mut self, r: Refetch) -> Self {
        self.refetch_on_foreground = Some(r);
        self
    }

    /// Whether the queries components use refetch when the device comes
    /// back online (default [`Refetch::IfStale`]).
    pub fn refetch_on_reconnect(mut self, r: Refetch) -> Self {
        self.refetch_on_reconnect = Some(r);
        self
    }

    /// Refetches every `d` while a component uses the query and the app
    /// isn't in the background: for a price or a status that changes on
    /// the server. Off by default (`INFINITY`). When components ask for
    /// different intervals, the shortest is used.
    pub fn refetch_interval(mut self, d: Duration) -> Self {
        self.refetch_interval = Some(d);
        self
    }

    /// Whether [`refetch_interval`](Self::refetch_interval) carries on
    /// while the app is in the background (default false). The system may still
    /// suspend an app in the background, which stops it.
    pub fn refetch_interval_in_background(mut self, on: bool) -> Self {
        self.refetch_interval_in_background = Some(on);
        self
    }

    /// Whether fetches wait for the network (default
    /// [`NetworkMode::Online`]).
    pub fn network_mode(mut self, mode: NetworkMode) -> Self {
        self.network_mode = Some(mode);
        self
    }

    /// `self`, with the fields it leaves `None` taken from `below`.
    pub(crate) fn or(&self, below: &QueryDefaults) -> QueryDefaults {
        QueryDefaults {
            stale_time: self.stale_time.or(below.stale_time),
            gc_time: self.gc_time.or(below.gc_time),
            retry: self.retry.clone().or_else(|| below.retry.clone()),
            retry_delay: self
                .retry_delay
                .clone()
                .or_else(|| below.retry_delay.clone()),
            refetch_on_mount: self.refetch_on_mount.or(below.refetch_on_mount),
            refetch_on_foreground: self.refetch_on_foreground.or(below.refetch_on_foreground),
            refetch_on_reconnect: self.refetch_on_reconnect.or(below.refetch_on_reconnect),
            refetch_interval: self.refetch_interval.or(below.refetch_interval),
            refetch_interval_in_background: self
                .refetch_interval_in_background
                .or(below.refetch_interval_in_background),
            network_mode: self.network_mode.or(below.network_mode),
        }
    }

    pub(crate) fn resolve(&self) -> Config {
        Config {
            stale_time: self.stale_time.unwrap_or(Duration::ZERO),
            gc_time: self.gc_time.unwrap_or(Duration::from_secs(5 * 60)),
            retry: self.retry.clone().unwrap_or(Retry::Count(3)),
            retry_delay: self.retry_delay.clone().unwrap_or(RetryDelay::Exponential {
                base: Duration::from_secs(1),
                max: Duration::from_secs(30),
            }),
            refetch_on_mount: self.refetch_on_mount.unwrap_or(Refetch::IfStale),
            refetch_on_foreground: self.refetch_on_foreground.unwrap_or(Refetch::IfStale),
            refetch_on_reconnect: self.refetch_on_reconnect.unwrap_or(Refetch::IfStale),
            // Zero would refetch in a loop: off, like INFINITY.
            refetch_interval: self
                .refetch_interval
                .filter(|d| !d.is_zero() && *d != INFINITY),
            refetch_interval_in_background: self.refetch_interval_in_background.unwrap_or(false),
            network_mode: self.network_mode.unwrap_or_default(),
        }
    }
}

/// Options with every level applied.
#[derive(Clone, Debug)]
pub(crate) struct Config {
    pub stale_time: Duration,
    pub gc_time: Duration,
    pub retry: Retry,
    pub retry_delay: RetryDelay,
    pub refetch_on_mount: Refetch,
    pub refetch_on_foreground: Refetch,
    pub refetch_on_reconnect: Refetch,
    /// `None`: no interval.
    pub refetch_interval: Option<Duration>,
    pub refetch_interval_in_background: bool,
    pub network_mode: NetworkMode,
}

pub(crate) type SelectFn<T, U> = Rc<dyn Fn(&T) -> U>;
pub(crate) type FetcherFactory<K> = Rc<dyn Fn(&K) -> Rc<dyn Fetcher>>;

pub(crate) type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What a query shows while it has no data of its own.
pub(crate) enum Placeholder<T> {
    None,
    Value(Rc<T>),
    KeepPrevious,
}

impl<T> Clone for Placeholder<T> {
    fn clone(&self) -> Self {
        match self {
            Placeholder::None => Placeholder::None,
            Placeholder::Value(v) => Placeholder::Value(v.clone()),
            Placeholder::KeepPrevious => Placeholder::KeepPrevious,
        }
    }
}

/// Everything about one query: its key, how to fetch it, and its options.
/// Make one with [`query_options`], then pass it to
/// [`use_query_with`](crate::use_query_with),
/// [`QueryClient::prefetch_query`](crate::QueryClient::prefetch_query) or
/// [`QueryClient::get_query_data`](crate::QueryClient::get_query_data), so
/// the key, the fetch function and the data type are written once.
///
/// `U` is what components see: `T`, or what [`select`](Self::select)
/// derives from it.
///
/// ```ignore
/// fn note(id: u32) -> QueryOptions<(&'static str, u32), Note, nilk_http::Error> {
///     query_options(("note", id), |(_, id)| async move {
///         nilk_http::get(&format!("{API}/notes/{id}")).send().await?
///             .error_for_status()?.json()
///     })
///     .stale_time(Duration::from_secs(60))
/// }
///
/// let n = use_query_with(note(id));
/// client.prefetch_query(note(next_id));
/// ```
pub struct QueryOptions<K, T, E, U = T> {
    pub(crate) key_value: K,
    pub(crate) key: QueryKey,
    /// Makes the fetcher for a key: one fetch for a plain query, pages for
    /// an infinite one.
    pub(crate) fetcher: FetcherFactory<K>,
    pub(crate) defaults: QueryDefaults,
    pub(crate) enabled: bool,
    pub(crate) initial_data: Option<(Rc<T>, Option<Instant>)>,
    pub(crate) placeholder: Placeholder<T>,
    pub(crate) select: Option<SelectFn<T, U>>,
    pub(crate) error: PhantomData<fn() -> E>,
}

impl<K: Clone, T, E, U> Clone for QueryOptions<K, T, E, U> {
    fn clone(&self) -> Self {
        QueryOptions {
            key_value: self.key_value.clone(),
            key: self.key.clone(),
            fetcher: self.fetcher.clone(),
            defaults: self.defaults.clone(),
            enabled: self.enabled,
            initial_data: self.initial_data.clone(),
            placeholder: self.placeholder.clone(),
            select: self.select.clone(),
            error: PhantomData,
        }
    }
}

/// The options of a query whose data is fetched by `fetch(key)`. The
/// future runs on the task pool; it's called again for each retry and
/// refetch, with a clone of the key.
pub fn query_options<K, T, E, Fut>(
    key: K,
    fetch: impl Fn(K) -> Fut + 'static,
) -> QueryOptions<K, T, E, T>
where
    K: Serialize + Clone + 'static,
    T: PartialEq + Send + 'static,
    E: Send + 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    let fetch: Rc<dyn Fn(K) -> BoxFuture<Result<T, E>>> = Rc::new(move |k| Box::pin(fetch(k)));
    QueryOptions {
        key: QueryKey::new(&key),
        key_value: key,
        fetcher: Rc::new(move |k: &K| -> Rc<dyn Fetcher> {
            Rc::new(TypedFetcher {
                key: k.clone(),
                fetch: fetch.clone(),
            })
        }),
        defaults: QueryDefaults::default(),
        enabled: true,
        initial_data: None,
        placeholder: Placeholder::None,
        select: None,
        error: PhantomData,
    }
}

impl<K, T, E, U> QueryOptions<K, T, E, U> {
    /// The query's key.
    pub fn query_key(&self) -> &QueryKey {
        &self.key
    }

    /// See [`QueryDefaults::stale_time`].
    pub fn stale_time(mut self, d: Duration) -> Self {
        self.defaults.stale_time = Some(d);
        self
    }

    /// See [`QueryDefaults::gc_time`].
    pub fn gc_time(mut self, d: Duration) -> Self {
        self.defaults.gc_time = Some(d);
        self
    }

    /// See [`QueryDefaults::retry`].
    pub fn retry(mut self, r: Retry) -> Self {
        self.defaults.retry = Some(r);
        self
    }

    /// See [`QueryDefaults::retry_delay`].
    pub fn retry_delay(mut self, d: RetryDelay) -> Self {
        self.defaults.retry_delay = Some(d);
        self
    }

    /// See [`QueryDefaults::refetch_on_mount`].
    pub fn refetch_on_mount(mut self, r: Refetch) -> Self {
        self.defaults.refetch_on_mount = Some(r);
        self
    }

    /// See [`QueryDefaults::refetch_on_foreground`].
    pub fn refetch_on_foreground(mut self, r: Refetch) -> Self {
        self.defaults.refetch_on_foreground = Some(r);
        self
    }

    /// See [`QueryDefaults::refetch_on_reconnect`].
    pub fn refetch_on_reconnect(mut self, r: Refetch) -> Self {
        self.defaults.refetch_on_reconnect = Some(r);
        self
    }

    /// See [`QueryDefaults::refetch_interval`].
    pub fn refetch_interval(mut self, d: Duration) -> Self {
        self.defaults.refetch_interval = Some(d);
        self
    }

    /// See [`QueryDefaults::refetch_interval_in_background`].
    pub fn refetch_interval_in_background(mut self, on: bool) -> Self {
        self.defaults.refetch_interval_in_background = Some(on);
        self
    }

    /// See [`QueryDefaults::network_mode`].
    pub fn network_mode(mut self, mode: NetworkMode) -> Self {
        self.defaults.network_mode = Some(mode);
        self
    }

    /// Whether the query fetches by itself (default true). A disabled
    /// query only fetches through [`Query::refetch`](crate::Query::refetch);
    /// use it for a query that needs data from another one first.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Data to put in the cache if it has none for this key, as if it had
    /// just been fetched. Whether it is refetched at once depends on
    /// `stale_time`; see [`initial_data_updated_at`](Self::initial_data_updated_at).
    pub fn initial_data(mut self, data: T) -> Self {
        let at = self.initial_data.take().and_then(|(_, at)| at);
        self.initial_data = Some((Rc::new(data), at));
        self
    }

    /// When the initial data was fetched (default: now), so a `stale_time`
    /// counts from then.
    pub fn initial_data_updated_at(mut self, at: Instant) -> Self {
        if let Some((_, when)) = &mut self.initial_data {
            *when = Some(at);
        }
        self
    }

    /// Data to show while the query has none, without putting it in the
    /// cache. The query is a success meanwhile, with
    /// [`is_placeholder_data`](crate::Query::is_placeholder_data).
    pub fn placeholder_data(mut self, data: T) -> Self {
        self.placeholder = Placeholder::Value(Rc::new(data));
        self
    }

    /// While the key changes to one with no data, shows the previous key's
    /// data (as placeholder data). For pagination.
    pub fn keep_previous_data(mut self) -> Self {
        self.placeholder = Placeholder::KeepPrevious;
        self
    }

    /// Components see `f(&data)` instead of the data. A component re-renders
    /// only when what `f` returns changes.
    pub fn select<V>(self, f: impl Fn(&T) -> V + 'static) -> QueryOptions<K, T, E, V>
    where
        V: PartialEq,
    {
        QueryOptions {
            key_value: self.key_value,
            key: self.key,
            fetcher: self.fetcher,
            defaults: self.defaults,
            enabled: self.enabled,
            initial_data: self.initial_data,
            placeholder: self.placeholder,
            select: Some(Rc::new(f)),
            error: PhantomData,
        }
    }
}
