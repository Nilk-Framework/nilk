//! Data fetching for Nilk apps, in the style of TanStack Query.
//!
//! Queries are cached by key and shared between components: a list shown
//! on two screens is fetched once, a screen you go back to shows its data
//! at once (refetching it in the background if stale), failed fetches are
//! retried, and a mutation invalidates the queries it changed.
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
//! - [`QueryKey`] and [`QueryFilters`]: which query, or which queries.
//! - [`testing::TestClock`]: a clock tests control.

mod client;
mod key;
mod observer;
mod options;
pub mod testing;

pub use client::{
    FetchStatus, QueryClient, QueryFilters, QueryState, QueryType, RefetchType, Status,
};
pub use key::QueryKey;
pub use observer::{Query, QueryStatus, use_is_fetching, use_query, use_query_with};
pub use options::{
    INFINITY, QueryDefaults, QueryOptions, RefetchOnMount, Retry, RetryDelay, RetryFn,
    query_options,
};

/// Makes `client` the cache of this component and every component below
/// it. Call it in the root component, with a client made once: a new
/// client on every render would start an empty cache each time.
///
/// ```ignore
/// provide_query_client(use_hook(QueryClient::new));
/// ```
pub fn provide_query_client(client: QueryClient) {
    nilk::provide_context(client);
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
