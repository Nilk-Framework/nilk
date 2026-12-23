//! Infinite queries ([`use_infinite_query`]): a list fetched a page at a
//! time, as the user scrolls.

use std::any::Any;
use std::cell::RefCell;
use std::future::Future;
use std::marker::PhantomData;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nilk::{Signal, use_hook};
use serde::Serialize;

use crate::client::{Direction, FetchFuture, Fetcher, QueryClient};
use crate::key::QueryKey;
use crate::observer::{Query, use_query_with};
use crate::options::{
    BoxFuture, NetworkMode, Placeholder, QueryDefaults, QueryOptions, Refetch, Retry, RetryDelay,
};
use crate::use_query_client;

/// The data of an infinite query: the pages fetched so far, in order, and
/// the page param each was fetched with.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InfiniteData<T, P> {
    pub pages: Vec<T>,
    pub page_params: Vec<P>,
}

impl<T, P> Default for InfiniteData<T, P> {
    fn default() -> Self {
        InfiniteData {
            pages: Vec::new(),
            page_params: Vec::new(),
        }
    }
}

impl<T, P> InfiniteData<T, P> {
    /// Every item of every page, in order: for a list of pages that are
    /// lists.
    ///
    /// ```ignore
    /// let posts: Vec<&Post> = data.items(|page| &page.posts).collect();
    /// ```
    pub fn items<'a, I: 'a>(
        &'a self,
        of: impl Fn(&'a T) -> &'a [I] + 'a,
    ) -> impl Iterator<Item = &'a I> + 'a {
        self.pages.iter().flat_map(move |p| of(p).iter())
    }
}

type PageFn<K, P, T, E> = Arc<dyn Fn(K, P) -> BoxFuture<Result<T, E>> + Send + Sync>;
type ParamFn<T, P> = Arc<dyn Fn(&T, &[T], &P, &[P]) -> Option<P> + Send + Sync>;

/// How an infinite query pages.
struct Spec<K, T, P, E> {
    fetch: PageFn<K, P, T, E>,
    initial: P,
    next: ParamFn<T, P>,
    previous: Option<ParamFn<T, P>>,
    max_pages: Option<usize>,
}

impl<K, T, P: Clone, E> Clone for Spec<K, T, P, E> {
    fn clone(&self) -> Self {
        Spec {
            fetch: self.fetch.clone(),
            initial: self.initial.clone(),
            next: self.next.clone(),
            previous: self.previous.clone(),
            max_pages: self.max_pages,
        }
    }
}

impl<K, T, P, E> Spec<K, T, P, E> {
    fn next_param(&self, d: &InfiniteData<T, P>) -> Option<P> {
        let (last, param) = (d.pages.last()?, d.page_params.last()?);
        (self.next)(last, &d.pages, param, &d.page_params)
    }

    fn previous_param(&self, d: &InfiniteData<T, P>) -> Option<P> {
        let previous = self.previous.as_ref()?;
        let (first, param) = (d.pages.first()?, d.page_params.first()?);
        previous(first, &d.pages, param, &d.page_params)
    }
}

struct InfiniteFetcher<K, T, P, E> {
    key: K,
    spec: Spec<K, T, P, E>,
}

fn boxed<T, P, E>(
    future: impl Future<Output = Result<InfiniteData<T, P>, E>> + Send + 'static,
) -> FetchFuture
where
    T: Send + 'static,
    P: Send + 'static,
    E: Send + 'static,
{
    Box::pin(async move {
        match future.await {
            Ok(data) => Ok(Box::new(data) as Box<dyn Any + Send>),
            Err(error) => Err(Box::new(error) as Box<dyn Any + Send>),
        }
    })
}

impl<K, T, P, E> Fetcher for InfiniteFetcher<K, T, P, E>
where
    K: Clone + Send + 'static,
    T: Clone + PartialEq + Send + 'static,
    P: Clone + PartialEq + Send + 'static,
    E: Send + 'static,
{
    fn start(&self, current: Option<&dyn Any>, direction: Direction) -> Option<FetchFuture> {
        let old = current
            .and_then(|c| c.downcast_ref::<InfiniteData<T, P>>())
            .filter(|d| !d.pages.is_empty())
            .cloned();
        let spec = self.spec.clone();
        let key = self.key.clone();
        let max = spec.max_pages.unwrap_or(usize::MAX).max(1);
        match (direction, old) {
            (Direction::Next, Some(mut data)) => {
                let param = spec.next_param(&data)?;
                Some(boxed::<T, P, E>(async move {
                    let page = (spec.fetch)(key, param.clone()).await?;
                    data.pages.push(page);
                    data.page_params.push(param);
                    if data.pages.len() > max {
                        let extra = data.pages.len() - max;
                        data.pages.drain(..extra);
                        data.page_params.drain(..extra);
                    }
                    Ok(data)
                }))
            }
            (Direction::Previous, Some(mut data)) => {
                let param = spec.previous_param(&data)?;
                Some(boxed::<T, P, E>(async move {
                    let page = (spec.fetch)(key, param.clone()).await?;
                    data.pages.insert(0, page);
                    data.page_params.insert(0, param);
                    data.pages.truncate(max);
                    data.page_params.truncate(max);
                    Ok(data)
                }))
            }
            // Refetch every page, in order, from the first page's param:
            // the params of later pages may have changed.
            (_, Some(old)) => {
                let count = old.pages.len();
                let first = old.page_params[0].clone();
                Some(boxed::<T, P, E>(async move {
                    let mut data = InfiniteData::default();
                    let mut param = first;
                    loop {
                        let page = (spec.fetch)(key.clone(), param.clone()).await?;
                        data.pages.push(page);
                        data.page_params.push(param);
                        if data.pages.len() >= count {
                            break;
                        }
                        match spec.next_param(&data) {
                            Some(p) => param = p,
                            None => break,
                        }
                    }
                    Ok(data)
                }))
            }
            (_, None) => {
                let param = spec.initial.clone();
                Some(boxed::<T, P, E>(async move {
                    let page = (spec.fetch)(key, param.clone()).await?;
                    Ok(InfiniteData {
                        pages: vec![page],
                        page_params: vec![param],
                    })
                }))
            }
        }
    }

    fn same(&self, old: &dyn Any, new: &dyn Any) -> bool {
        match (
            old.downcast_ref::<InfiniteData<T, P>>(),
            new.downcast_ref::<InfiniteData<T, P>>(),
        ) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }
}

/// Everything about one infinite query: its key, how to fetch a page and
/// find the next one, and its options. Make one with
/// [`infinite_query_options`], then pass it to [`use_infinite_query_with`]
/// or [`QueryClient::prefetch_infinite_query`].
///
/// `U` is what components see: the [`InfiniteData`], or what
/// [`select`](Self::select) derives from it.
pub struct InfiniteQueryOptions<K, T, P, E, U = InfiniteData<T, P>> {
    query: QueryOptions<K, InfiniteData<T, P>, E, U>,
    spec: Spec<K, T, P, E>,
}

impl<K: Clone, T, P: Clone, E, U> Clone for InfiniteQueryOptions<K, T, P, E, U> {
    fn clone(&self) -> Self {
        InfiniteQueryOptions {
            query: self.query.clone(),
            spec: self.spec.clone(),
        }
    }
}

/// The options of an infinite query. `fetch(key, page_param)` fetches a
/// page; the first is fetched with `initial_page_param`, and each after it
/// with what `get_next_page_param(last_page, pages, last_param, params)`
/// returns, until it returns `None`.
///
/// The functions run on the task pool when every page is refetched, so
/// they must be `Send + Sync`: capture `Arc`s and strings, not signals.
///
/// ```ignore
/// infinite_query_options(
///     "feed",
///     0u32,
///     |_, cursor| async move {
///         nilk_http::get(&format!("{API}/feed?cursor={cursor}")).send().await?
///             .error_for_status()?.json::<FeedPage>()
///     },
///     |last: &FeedPage, _, _, _| last.next_cursor,
/// )
/// ```
pub fn infinite_query_options<K, T, P, E, Fut>(
    key: K,
    initial_page_param: P,
    fetch: impl Fn(K, P) -> Fut + Send + Sync + 'static,
    get_next_page_param: impl Fn(&T, &[T], &P, &[P]) -> Option<P> + Send + Sync + 'static,
) -> InfiniteQueryOptions<K, T, P, E>
where
    K: Serialize + Clone + Send + 'static,
    T: Clone + PartialEq + Send + 'static,
    P: Clone + PartialEq + Send + 'static,
    E: Send + 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    let spec = Spec {
        fetch: Arc::new(move |k, p| Box::pin(fetch(k, p)) as BoxFuture<Result<T, E>>),
        initial: initial_page_param,
        next: Arc::new(get_next_page_param),
        previous: None,
        max_pages: None,
    };
    InfiniteQueryOptions {
        query: QueryOptions {
            key: QueryKey::new(&key),
            key_value: key,
            fetcher: fetcher_for(&spec),
            defaults: QueryDefaults::default(),
            enabled: true,
            initial_data: None,
            placeholder: Placeholder::None,
            select: None,
            error: PhantomData,
        },
        spec,
    }
}

fn fetcher_for<K, T, P, E>(spec: &Spec<K, T, P, E>) -> crate::options::FetcherFactory<K>
where
    K: Clone + Send + 'static,
    T: Clone + PartialEq + Send + 'static,
    P: Clone + PartialEq + Send + 'static,
    E: Send + 'static,
{
    let spec = spec.clone();
    Rc::new(move |k: &K| -> Rc<dyn Fetcher> {
        Rc::new(InfiniteFetcher {
            key: k.clone(),
            spec: spec.clone(),
        })
    })
}

impl<K, T, P, E, U> InfiniteQueryOptions<K, T, P, E, U>
where
    K: Clone + Send + 'static,
    T: Clone + PartialEq + Send + 'static,
    P: Clone + PartialEq + Send + 'static,
    E: Send + 'static,
{
    /// The query's key.
    pub fn query_key(&self) -> &QueryKey {
        &self.query.key
    }

    /// How to find the page before the first one:
    /// `get_previous_page_param(first_page, pages, first_param, params)`,
    /// `None` when there is none. Without it there are no previous pages.
    pub fn get_previous_page_param(
        mut self,
        f: impl Fn(&T, &[T], &P, &[P]) -> Option<P> + Send + Sync + 'static,
    ) -> Self {
        self.spec.previous = Some(Arc::new(f));
        self.query.fetcher = fetcher_for(&self.spec);
        self
    }

    /// Keeps at most `n` pages: fetching a page after them drops the first,
    /// and before them, the last. A refetch then refetches only those.
    pub fn max_pages(mut self, n: usize) -> Self {
        self.spec.max_pages = Some(n);
        self.query.fetcher = fetcher_for(&self.spec);
        self
    }

    /// See [`QueryDefaults::stale_time`].
    pub fn stale_time(mut self, d: Duration) -> Self {
        self.query = self.query.stale_time(d);
        self
    }

    /// See [`QueryDefaults::gc_time`].
    pub fn gc_time(mut self, d: Duration) -> Self {
        self.query = self.query.gc_time(d);
        self
    }

    /// See [`QueryDefaults::retry`]. A refetch of every page retries from
    /// the first.
    pub fn retry(mut self, r: Retry) -> Self {
        self.query = self.query.retry(r);
        self
    }

    /// See [`QueryDefaults::retry_delay`].
    pub fn retry_delay(mut self, d: RetryDelay) -> Self {
        self.query = self.query.retry_delay(d);
        self
    }

    /// See [`QueryDefaults::refetch_on_mount`].
    pub fn refetch_on_mount(mut self, r: Refetch) -> Self {
        self.query = self.query.refetch_on_mount(r);
        self
    }

    /// See [`QueryDefaults::refetch_on_foreground`]. Every page is
    /// refetched, in order.
    pub fn refetch_on_foreground(mut self, r: Refetch) -> Self {
        self.query = self.query.refetch_on_foreground(r);
        self
    }

    /// See [`QueryDefaults::refetch_on_reconnect`]. Every page is
    /// refetched, in order.
    pub fn refetch_on_reconnect(mut self, r: Refetch) -> Self {
        self.query = self.query.refetch_on_reconnect(r);
        self
    }

    /// See [`QueryDefaults::refetch_interval`]. Every page is refetched,
    /// in order.
    pub fn refetch_interval(mut self, d: Duration) -> Self {
        self.query = self.query.refetch_interval(d);
        self
    }

    /// See [`QueryDefaults::refetch_interval_in_background`].
    pub fn refetch_interval_in_background(mut self, on: bool) -> Self {
        self.query = self.query.refetch_interval_in_background(on);
        self
    }

    /// See [`QueryDefaults::network_mode`].
    pub fn network_mode(mut self, mode: NetworkMode) -> Self {
        self.query = self.query.network_mode(mode);
        self
    }

    /// See [`QueryOptions::enabled`].
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.query = self.query.enabled(enabled);
        self
    }

    /// See [`QueryOptions::initial_data`].
    pub fn initial_data(mut self, data: InfiniteData<T, P>) -> Self {
        self.query = self.query.initial_data(data);
        self
    }

    /// See [`QueryOptions::initial_data_updated_at`].
    pub fn initial_data_updated_at(mut self, at: Instant) -> Self {
        self.query = self.query.initial_data_updated_at(at);
        self
    }

    /// See [`QueryOptions::placeholder_data`].
    pub fn placeholder_data(mut self, data: InfiniteData<T, P>) -> Self {
        self.query = self.query.placeholder_data(data);
        self
    }

    /// See [`QueryOptions::keep_previous_data`].
    pub fn keep_previous_data(mut self) -> Self {
        self.query = self.query.keep_previous_data();
        self
    }

    /// Components see `f(&data)`: say, every item of every page in one
    /// list. They re-render only when it changes.
    pub fn select<V: PartialEq>(
        self,
        f: impl Fn(&InfiniteData<T, P>) -> V + 'static,
    ) -> InfiniteQueryOptions<K, T, P, E, V> {
        InfiniteQueryOptions {
            query: self.query.select(f),
            spec: self.spec,
        }
    }
}

/// Fetches and checks pages for an [`InfiniteQuery`], erased so the handle
/// needs only `U, E`.
trait Pager {
    fn has(&self, direction: Direction) -> bool;
    fn fetch(&self, direction: Direction);
    fn fetching(&self) -> Option<Direction>;
}

struct PagerCell<K, T, P, E> {
    client: QueryClient,
    key: RefCell<QueryKey>,
    spec: RefCell<Spec<K, T, P, E>>,
}

impl<K, T, P, E> Pager for PagerCell<K, T, P, E>
where
    T: 'static,
    P: 'static,
{
    fn has(&self, direction: Direction) -> bool {
        let key = self.key.borrow().clone();
        let data = self.client.with_entry(&key, |e| e.data.clone()).flatten();
        let Some(data) = data else {
            return false;
        };
        let Some(data) = data.downcast_ref::<InfiniteData<T, P>>() else {
            return false;
        };
        let spec = self.spec.borrow();
        match direction {
            Direction::Next => spec.next_param(data).is_some(),
            Direction::Previous => spec.previous_param(data).is_some(),
            Direction::Refetch => true,
        }
    }

    fn fetch(&self, direction: Direction) {
        if self.has(direction) {
            let key = self.key.borrow().clone();
            self.client.fetch_page(&key, direction);
        }
    }

    fn fetching(&self) -> Option<Direction> {
        let key = self.key.borrow().clone();
        self.client
            .with_entry(&key, |e| e.fetch_direction())
            .flatten()
    }
}

/// An infinite query used by a component ([`use_infinite_query`]). It
/// derefs to a [`Query`] of the pages: `status()`, `data()`,
/// `is_fetching()`, `refetch()` (which refetches every page) and the rest
/// work as for any query. It is `Copy`.
pub struct InfiniteQuery<U: 'static, E: 'static> {
    query: Query<U, E>,
    pager: Signal<Rc<dyn Pager>>,
}

impl<U, E> Clone for InfiniteQuery<U, E> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<U, E> Copy for InfiniteQuery<U, E> {}

impl<U: 'static, E: 'static> Deref for InfiniteQuery<U, E> {
    type Target = Query<U, E>;
    fn deref(&self) -> &Query<U, E> {
        &self.query
    }
}

impl<U: 'static, E: 'static> InfiniteQuery<U, E> {
    fn read<R>(&self, f: impl FnOnce(&dyn Pager) -> R) -> R {
        self.query.track();
        self.pager.with_peek(|p| f(&**p))
    }

    /// Fetches the page after the last one, if there is one and nothing is
    /// fetching: call it when the list's end is reached.
    pub fn fetch_next_page(&self) {
        self.pager.with_peek(|p| p.fetch(Direction::Next));
    }

    /// Fetches the page before the first one, if there is one and nothing
    /// is fetching.
    pub fn fetch_previous_page(&self) {
        self.pager.with_peek(|p| p.fetch(Direction::Previous));
    }

    /// `get_next_page_param` returns a param for the last page.
    pub fn has_next_page(&self) -> bool {
        self.read(|p| p.has(Direction::Next))
    }

    /// `get_previous_page_param` returns a param for the first page.
    pub fn has_previous_page(&self) -> bool {
        self.read(|p| p.has(Direction::Previous))
    }

    /// The next page is being fetched: show a spinner at the end.
    pub fn is_fetching_next_page(&self) -> bool {
        self.read(|p| p.fetching() == Some(Direction::Next))
    }

    /// The previous page is being fetched.
    pub fn is_fetching_previous_page(&self) -> bool {
        self.read(|p| p.fetching() == Some(Direction::Previous))
    }
}

/// Uses the infinite query `options` describe
/// ([`infinite_query_options`]). The first page is fetched like any query;
/// later pages with [`InfiniteQuery::fetch_next_page`].
///
/// ```ignore
/// let feed = use_infinite_query_with(feed_options());
/// let posts: Vec<Post> = feed
///     .with_data(|d| d.map(|d| d.items(|p| &p.posts).cloned().collect()))
///     .unwrap_or_default();
/// ui! {
///     FlatList::new()
///         .data(posts)
///         .render_item(|post, _| PostRow(post.clone()))
///         .on_end_reached(move |_| feed.fetch_next_page())
/// }
/// ```
pub fn use_infinite_query_with<K, T, P, E, U>(
    options: InfiniteQueryOptions<K, T, P, E, U>,
) -> InfiniteQuery<U, E>
where
    K: Clone + Send + 'static,
    T: Clone + PartialEq + Send + 'static,
    P: Clone + PartialEq + Send + 'static,
    E: Send + 'static,
    U: PartialEq + 'static,
{
    let client = use_query_client();
    let InfiniteQueryOptions { query, spec } = options;
    let key = query.key.clone();
    let mut fresh = Some((key.clone(), spec.clone()));
    let (cell, pager) = use_hook(|| {
        let (key, spec) = fresh.take().expect("first render");
        let cell = Rc::new(PagerCell {
            client,
            key: RefCell::new(key),
            spec: RefCell::new(spec),
        });
        let pager: Rc<dyn Pager> = cell.clone();
        (cell, Signal::new(pager))
    });
    if fresh.is_some() {
        *cell.key.borrow_mut() = key;
        *cell.spec.borrow_mut() = spec;
    }
    InfiniteQuery {
        query: use_query_with(query),
        pager,
    }
}

/// [`use_infinite_query_with`] for the options
/// `infinite_query_options(key, initial_page_param, fetch, get_next_page_param)`.
pub fn use_infinite_query<K, T, P, E, Fut>(
    key: K,
    initial_page_param: P,
    fetch: impl Fn(K, P) -> Fut + Send + Sync + 'static,
    get_next_page_param: impl Fn(&T, &[T], &P, &[P]) -> Option<P> + Send + Sync + 'static,
) -> InfiniteQuery<InfiniteData<T, P>, E>
where
    K: Serialize + Clone + Send + 'static,
    T: Clone + PartialEq + Send + 'static,
    P: Clone + PartialEq + Send + 'static,
    E: Send + 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    use_infinite_query_with(infinite_query_options(
        key,
        initial_page_param,
        fetch,
        get_next_page_param,
    ))
}

impl QueryClient {
    /// Fetches an infinite query's first page into the cache unless its
    /// data is fresh. See [`prefetch_query`](Self::prefetch_query).
    pub fn prefetch_infinite_query<K, T, P, E, U>(
        &self,
        options: InfiniteQueryOptions<K, T, P, E, U>,
    ) where
        K: Clone + Send + 'static,
        T: Clone + PartialEq + Send + 'static,
        P: Clone + PartialEq + Send + 'static,
        E: Send + 'static,
    {
        self.prefetch_query(options.query);
    }
}
