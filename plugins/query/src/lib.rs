//! Data fetching for Nilk apps, in the style of TanStack Query.
//!
//! Queries are cached by key and shared between components: a list shown
//! on two screens is fetched once, a screen you go back to shows its data
//! at once (refetching it in the background if stale), failed fetches are
//! retried, and a mutation invalidates the queries it changed, or updates
//! them optimistically and rolls back if it fails.
//!
//! The cache doesn't care where data comes from: a query's fetch is any
//! future, such as a `nilk_http` request, a plugin call or a web3 RPC.
//!
//! ```ignore
//! use nilk_query::*;
//!
//! #[component]
//! fn App() -> Widget {
//!     provide_query_client(use_hook(QueryClient::new));
//!     ui! { Notes() }
//! }
//!
//! #[component]
//! fn Notes() -> Widget {
//!     let notes = use_query("notes", |_| async {
//!         nilk_http::get(API).send().await?.error_for_status()?.json::<Vec<Note>>()
//!     });
//!     let client = use_query_client();
//!     match notes.status() {
//!         QueryStatus::Pending => ui! { Text("Loading…") },
//!         QueryStatus::Error(e) => ui! { Text("Couldn't load: {e}") },
//!         QueryStatus::Success(list) => ui! {
//!             Column(children: [
//!                 Button(label: "Refresh", on_pressed: move |_| client.invalidate("notes")),
//!                 for n in list { Text("{n.title}") },
//!             ])
//!         },
//!     }
//! }
//! ```
//!
//! The parts:
//! - [`QueryClient`]: the cache. Read and write data with
//!   [`get_query_data`](QueryClient::get_query_data) and
//!   [`set_query_data`](QueryClient::set_query_data); refresh with
//!   [`invalidate`](QueryClient::invalidate); warm it with
//!   [`prefetch_query`](QueryClient::prefetch_query).
//! - [`use_query`] and [`use_query_with`]: a component using a query, as a
//!   [`Query`] handle.
//! - [`query_options`]: a query's key, fetch and options in one value.
//! - [`use_infinite_query`] and [`infinite_query_options`]: a list fetched
//!   a page at a time, as an [`InfiniteQuery`] of [`InfiniteData`].
//! - [`use_queries`]: a list of queries whose length can change.
//! - [`use_mutation`] and [`use_mutation_with`]: a change sent to a
//!   server, as a [`Mutation`] handle, configured by [`mutation_options`]
//!   with callbacks for invalidation and optimistic updates.
//! - [`use_is_fetching`], [`use_is_mutating`] and [`use_mutation_state`]:
//!   what is running anywhere in the app.
//! - [`QueryKey`], [`QueryFilters`] and [`MutationFilters`]: which query or
//!   mutation, or which ones.
//! - Cache events: [`QueryClient::on_query_error`] and friends for every
//!   query and mutation, and [`QueryClient::subscribe`].
//! - Focus and network: queries refetch when the app returns to the
//!   foreground or the device reconnects; offline, fetches and mutations
//!   pause ([`NetworkMode`]) and carry on when it reconnects. Intervals:
//!   [`QueryDefaults::refetch_interval`].
//! - [`testing::TestClock`]: a clock tests control.

mod client;
mod events;
mod infinite;
mod key;
mod mutation;
mod observer;
mod options;
pub mod testing;

pub use client::{
    FetchStatus, QueryClient, QueryFilters, QueryState, QueryType, RefetchType, Status,
};
pub use events::{CacheEvent, SubscriptionId};
pub use infinite::{
    InfiniteData, InfiniteQuery, InfiniteQueryOptions, infinite_query_options, use_infinite_query,
    use_infinite_query_with,
};
pub use key::QueryKey;
pub use mutation::{
    MutateCallbacks, MutateFuture, Mutation, MutationDefaults, MutationFilters, MutationOptions,
    MutationState, MutationStatus, MutationStatusKind, mutation_options, use_is_mutating,
    use_mutation, use_mutation_state, use_mutation_with,
};
pub use observer::{Query, QueryStatus, use_is_fetching, use_queries, use_query, use_query_with};
pub use options::{
    INFINITY, NetworkMode, QueryDefaults, QueryOptions, Refetch, RefetchOnMount, Retry, RetryDelay,
    RetryFn, query_options,
};

/// Makes `client` the cache of this component and every component below
/// it. Call it in the root component, on every render (it uses hooks),
/// with a client made once: a new client on every render would start an
/// empty cache each time.
///
/// It also tells the client when the app goes to the background and comes
/// back ([`use_app_state`](nilk::use_app_state)), and when the device goes
/// offline or back online ([`nilk_network`]), for
/// [`refetch_on_foreground`](QueryDefaults::refetch_on_foreground),
/// [`refetch_on_reconnect`](QueryDefaults::refetch_on_reconnect) and
/// [`NetworkMode`].
///
/// ```ignore
/// provide_query_client(use_hook(QueryClient::new));
/// ```
pub fn provide_query_client(client: QueryClient) {
    nilk::provide_context(client.clone());
    nilk::use_hook(move || {
        let c = client.clone();
        nilk::create_effect(move || {
            // Inactive (launching, a system dialog over the app, the app
            // switcher) changes nothing: only coming back from the
            // background refetches, not closing a permission prompt.
            let focused = match nilk::use_app_state() {
                nilk::AppState::Active => Some(true),
                nilk::AppState::Background => Some(false),
                nilk::AppState::Inactive => None,
            };
            if let Some(focused) = focused {
                nilk::untrack(|| c.set_focused(focused));
            }
        });
        nilk_network::listen(move |s| client.set_online(s.online));
    });
}

/// The [`QueryClient`] provided above this component.
///
/// # Panics
///
/// If no component above called [`provide_query_client`].
pub fn use_query_client() -> QueryClient {
    nilk::use_context::<QueryClient>().expect(
        "no QueryClient: call provide_query_client(QueryClient::new()) in the root component",
    )
}
