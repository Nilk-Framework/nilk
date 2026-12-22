//! Infinite queries and `use_queries` on the mock backend.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nilk::prelude::*;
use nilk::task::sleep;
use nilk_query::testing::TestClock;
use nilk_query::*;
use nilk_test::TestApp;

/// Ten items, served three to a page from a cursor.
#[derive(Default)]
struct Server {
    calls: AtomicUsize,
    hold: AtomicBool,
    fail: AtomicBool,
    /// Added to every item times 100: what changed on the server.
    version: AtomicU32,
    cursors: Mutex<Vec<u32>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Page {
    items: Vec<u32>,
    next: Option<u32>,
    prev: Option<u32>,
}

const TOTAL: u32 = 10;

impl Server {
    fn new() -> Arc<Server> {
        Arc::new(Server::default())
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn cursors(&self) -> Vec<u32> {
        self.cursors.lock().unwrap().clone()
    }

    async fn page(self: Arc<Self>, cursor: u32) -> Result<Page, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.cursors.lock().unwrap().push(cursor);
        while self.hold.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(1)).await;
        }
        sleep(Duration::from_millis(1)).await;
        if self.fail.load(Ordering::SeqCst) {
            return Err(format!("failed {cursor}"));
        }
        let v = self.version.load(Ordering::SeqCst) * 100;
        let end = (cursor + 3).min(TOTAL);
        Ok(Page {
            items: (cursor..end).map(|i| i + v).collect(),
            next: (end < TOTAL).then_some(end),
            prev: cursor.checked_sub(3),
        })
    }

    async fn name(self: Arc<Self>, id: u32) -> Result<String, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        sleep(Duration::from_millis(1)).await;
        Ok(format!("user{id}"))
    }
}

fn feed(server: &Arc<Server>, from: u32) -> InfiniteQueryOptions<&'static str, Page, u32, String> {
    let s = server.clone();
    infinite_query_options(
        "feed",
        from,
        move |_, cursor| s.clone().page(cursor),
        |last: &Page, _, _, _| last.next,
    )
    .get_previous_page_param(|first: &Page, _, _, _| first.prev)
}

fn describe(q: InfiniteQuery<InfiniteData<Page, u32>, String>) -> String {
    let pages = q
        .with_data(|d| {
            d.map(|d| {
                d.pages
                    .iter()
                    .map(|p| {
                        p.items
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(",")
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            })
        })
        .unwrap_or_else(|| "-".to_owned());
    let mut s = format!("pages [{pages}]");
    if let Some(e) = q.error() {
        s.push_str(&format!(" error {e}"));
    }
    if q.has_next_page() {
        s.push_str(" next");
    }
    if q.has_previous_page() {
        s.push_str(" prev");
    }
    if q.is_fetching_next_page() {
        s.push_str(" (fetching next)");
    }
    if q.is_fetching_previous_page() {
        s.push_str(" (fetching prev)");
    }
    s
}

fn app(
    client: &QueryClient,
    make: impl Fn() -> InfiniteQueryOptions<&'static str, Page, u32, String> + 'static,
) -> TestApp {
    let client = client.clone();
    TestApp::with(move || {
        provide_query_client(client.clone());
        let q = use_infinite_query_with(make());
        let text = format!("feed: {}", describe(q));
        ui! {
            Column(children: [
                Text(text),
                Button(label: "Next", on_pressed: move |_| q.fetch_next_page()),
                Button(label: "Prev", on_pressed: move |_| q.fetch_previous_page()),
                Button(label: "Refetch", on_pressed: move |_| q.refetch()),
            ])
        }
    })
}

fn has(app: &TestApp, text: &str) -> bool {
    app.tree().contains(text)
}

#[track_caller]
fn assert_shows(app: &TestApp, text: &str) {
    assert!(has(app, text), "expected {text:?} in\n{}", app.tree());
}

#[test]
fn pages_are_fetched_one_after_another_until_there_are_no_more() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app(&client, move || feed(&s, 0));
    app.settle();
    assert_shows(&app, "feed: pages [0,1,2] next\"");

    server.hold.store(true, Ordering::SeqCst);
    app.press_button("Next");
    app.flush();
    assert_shows(&app, "feed: pages [0,1,2] next (fetching next)");
    // A second press while it fetches doesn't fetch again.
    app.press_button("Next");
    server.hold.store(false, Ordering::SeqCst);
    app.settle();
    assert_shows(&app, "feed: pages [0,1,2|3,4,5] next\"");
    assert_eq!(server.calls(), 2);

    app.press_button("Next");
    app.settle();
    app.press_button("Next");
    app.settle();
    assert_shows(&app, "feed: pages [0,1,2|3,4,5|6,7,8|9]\"");
    // No next page: pressing does nothing.
    app.press_button("Next");
    app.settle();
    assert_eq!(server.calls(), 4);
    assert_eq!(server.cursors(), [0, 3, 6, 9]);
}

#[test]
fn previous_pages_are_fetched_before_the_first() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app(&client, move || feed(&s, 6));
    app.settle();
    assert_shows(&app, "feed: pages [6,7,8] next prev\"");
    server.hold.store(true, Ordering::SeqCst);
    app.press_button("Prev");
    app.flush();
    assert_shows(&app, "(fetching prev)");
    server.hold.store(false, Ordering::SeqCst);
    app.settle();
    app.press_button("Prev");
    app.settle();
    assert_shows(&app, "feed: pages [0,1,2|3,4,5|6,7,8] next\"");
}

#[test]
fn a_refetch_reloads_every_page_in_order() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app(&client, move || feed(&s, 0));
    app.settle();
    app.press_button("Next");
    app.settle();
    server.version.store(1, Ordering::SeqCst);
    server.cursors.lock().unwrap().clear();
    app.press_button("Refetch");
    app.settle();
    assert_shows(&app, "feed: pages [100,101,102|103,104,105] next\"");
    assert_eq!(server.cursors(), [0, 3]);

    // Invalidation refetches every page too.
    server.version.store(2, Ordering::SeqCst);
    client.invalidate("feed");
    app.settle();
    assert_shows(&app, "feed: pages [200,201,202|203,204,205] next\"");
}

#[test]
fn max_pages_keeps_the_latest_pages() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app(&client, move || feed(&s, 0).max_pages(2));
    app.settle();
    app.press_button("Next");
    app.settle();
    app.press_button("Next");
    app.settle();
    assert_shows(&app, "feed: pages [3,4,5|6,7,8] next prev\"");
    // Back up: the last page is dropped.
    app.press_button("Prev");
    app.settle();
    assert_shows(&app, "feed: pages [0,1,2|3,4,5] next\"");
}

#[test]
fn a_failed_page_keeps_the_pages_before_it() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app(&client, move || feed(&s, 0));
    app.settle();
    server.fail.store(true, Ordering::SeqCst);
    app.press_button("Next");
    app.settle();
    assert_shows(&app, "feed: pages [0,1,2] error failed 3 next");
    server.fail.store(false, Ordering::SeqCst);
    app.press_button("Next");
    app.settle();
    assert_shows(&app, "feed: pages [0,1,2|3,4,5] next\"");
}

#[test]
fn select_flattens_the_pages() {
    let client = TestClock::new().client();
    let server = Server::new();
    let (c, s) = (client.clone(), server.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let q = use_infinite_query_with(
            feed(&s, 0).select(|d| d.items(|p| &p.items).copied().collect::<Vec<u32>>()),
        );
        let text = format!(
            "items: {:?} next: {}",
            q.data().unwrap_or_default(),
            q.has_next_page()
        );
        ui! {
            Column(children: [
                Text(text),
                Button(label: "Next", on_pressed: move |_| q.fetch_next_page()),
            ])
        }
    });
    app.settle();
    app.press_button("Next");
    app.settle();
    assert_shows(&app, "items: [0, 1, 2, 3, 4, 5] next: true");
}

#[test]
fn prefetch_fetches_the_first_page() {
    let client = TestClock::new().client();
    let server = Server::new();
    client.prefetch_infinite_query(feed(&server, 0));
    let mut app = TestApp::with({
        let client = client.clone();
        move || {
            provide_query_client(client.clone());
            ui! { Text("idle") }
        }
    });
    app.settle();
    let data = client
        .get_query_data::<InfiniteData<Page, u32>>("feed")
        .unwrap();
    assert_eq!(data.page_params, [0]);
    assert_eq!(data.pages[0].items, [0, 1, 2]);
}

fn names(
    server: &Arc<Server>,
    ids: &[u32],
) -> Vec<QueryOptions<(&'static str, u32), String, String>> {
    ids.iter()
        .map(|&id| {
            let s = server.clone();
            query_options(("user", id), move |(_, id)| s.clone().name(id))
                .stale_time(Duration::from_secs(60))
        })
        .collect()
}

#[test]
fn use_queries_fetches_only_the_keys_it_did_not_have() {
    let client = TestClock::new().client();
    let server = Server::new();
    let ids = Signal::new(vec![1u32, 2]);
    let (c, s) = (client.clone(), server.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let qs = use_queries(names(&s, &ids.get()));
        let shown: Vec<String> = qs
            .iter()
            .map(|q| q.data().unwrap_or_else(|| "…".to_owned()))
            .collect();
        let text = format!("users: {}", shown.join(","));
        ui! { Text(text) }
    });
    app.settle();
    assert_shows(&app, "users: user1,user2");
    assert_eq!(server.calls(), 2);

    ids.set(vec![2, 1, 3]);
    app.flush();
    assert_shows(&app, "users: user2,user1,…");
    app.settle();
    assert_shows(&app, "users: user2,user1,user3");
    assert_eq!(server.calls(), 3, "only user 3 was fetched");

    ids.set(vec![3]);
    app.settle();
    assert_shows(&app, "users: user3");
    assert_eq!(client.get_query_state(("user", 1)).unwrap().observers, 0);
    assert_eq!(client.get_query_state(("user", 3)).unwrap().observers, 1);
    assert_eq!(server.calls(), 3);
}

#[test]
fn use_queries_detaches_everything_on_unmount() {
    let client = TestClock::new().client();
    let server = Server::new();
    let visible = Signal::new(true);
    let (c, s) = (client.clone(), server.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        if visible.get() {
            let api = Api(s.clone());
            ui! { Users(api: api) }
        } else {
            ui! { Text("gone") }
        }
    });
    app.settle();
    assert_eq!(client.get_query_state(("user", 1)).unwrap().observers, 1);
    visible.set(false);
    app.settle();
    assert_eq!(client.get_query_state(("user", 1)).unwrap().observers, 0);
    assert_eq!(client.get_query_state(("user", 2)).unwrap().observers, 0);
}

#[derive(Clone)]
struct Api(Arc<Server>);
impl PartialEq for Api {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Users(api: Api) -> Widget {
    let qs = use_queries(names(&api.0, &[1, 2]));
    let text = format!("{} users", qs.len());
    ui! { Text(text) }
}
