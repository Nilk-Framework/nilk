//! Queries on the mock backend: caching, sharing, staleness, retries,
//! invalidation and the cache API.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nilk::prelude::*;
use nilk::task::sleep;
use nilk_query::testing::TestClock;
use nilk_query::*;
use nilk_test::TestApp;

/// A fake server, shared with the fetch futures on the task pool.
#[derive(Default)]
struct Server {
    calls: AtomicUsize,
    renders: AtomicUsize,
    /// Held requests wait until it's cleared.
    hold: AtomicBool,
    /// The answer: `Ok(v)` is served as `"v:key"`.
    answer: Mutex<Option<Result<String, String>>>,
}

impl Server {
    fn new(answer: &str) -> Arc<Server> {
        let s = Arc::new(Server::default());
        s.set(Ok(answer));
        s
    }

    fn set(&self, answer: Result<&str, &str>) {
        *self.answer.lock().unwrap() = Some(answer.map(str::to_owned).map_err(str::to_owned));
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn renders(&self) -> usize {
        self.renders.load(Ordering::SeqCst)
    }

    async fn fetch(self: Arc<Self>, key: String) -> Result<String, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        while self.hold.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(1)).await;
        }
        sleep(Duration::from_millis(1)).await;
        let answer = self.answer.lock().unwrap().clone().unwrap();
        answer.map(|v| format!("{v}:{key}"))
    }
}

/// Shared with the test: compared by pointer, as props must be `PartialEq`.
#[derive(Clone)]
struct Api(Arc<Server>);
impl PartialEq for Api {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Plain,
    Fresh,
    Retry2,
    KeepPrevious,
    Enabled(bool),
    Initial,
    Placeholder,
    Gc,
}

fn options(
    api: &Api,
    key: &str,
    mode: Mode,
) -> QueryOptions<(&'static str, String), String, String> {
    let server = api.0.clone();
    let o = query_options(("notes", key.to_owned()), move |(_, k)| {
        server.clone().fetch(k)
    });
    match mode {
        Mode::Plain => o,
        Mode::Fresh => o.stale_time(Duration::from_secs(60)),
        Mode::Retry2 => o
            .retry(Retry::Count(2))
            .retry_delay(RetryDelay::Fixed(Duration::ZERO)),
        Mode::KeepPrevious => o.keep_previous_data(),
        Mode::Enabled(on) => o.enabled(on),
        Mode::Initial => o.initial_data("initial".to_owned()),
        Mode::Placeholder => o.placeholder_data("placeholder".to_owned()),
        Mode::Gc => o.gc_time(Duration::from_secs(10)),
    }
}

fn describe(q: Query<String, String>) -> String {
    let mut s = match q.status() {
        QueryStatus::Pending => "pending".to_owned(),
        QueryStatus::Error(e) => format!("error {e}"),
        QueryStatus::Success(d) => d,
    };
    if q.is_fetching() {
        s.push_str(" (fetching)");
    }
    if q.is_placeholder_data() {
        s.push_str(" (placeholder)");
    }
    s
}

#[component]
fn Show(api: Api, name: String, id: String, mode: Mode) -> Widget {
    api.0.renders.fetch_add(1, Ordering::SeqCst);
    let q = use_query_with(options(&api, &id, mode));
    let text = format!("{name}: {}", describe(q));
    ui! { Text(text) }
}

/// An app with one `Show` per (name, key, mode) while `visible`.
fn app(
    client: &QueryClient,
    api: &Arc<Server>,
    visible: Signal<bool>,
    shows: Signal<Vec<(&'static str, String, Mode)>>,
) -> TestApp {
    let (client, api) = (client.clone(), Api(api.clone()));
    TestApp::with(move || {
        provide_query_client(client.clone());
        let children: Vec<Widget> = if visible.get() {
            shows
                .get()
                .into_iter()
                .map(|(name, key, mode)| {
                    let (api, name) = (api.clone(), name.to_owned());
                    ui! { Show(api: api, name: name, id: key, mode: mode) }
                })
                .collect()
        } else {
            Vec::new()
        };
        ui! { Column(children: children) }
    })
}

fn one(key: &str, mode: Mode) -> Signal<Vec<(&'static str, String, Mode)>> {
    Signal::new(vec![("a", key.to_owned(), mode)])
}

fn has(app: &TestApp, text: &str) -> bool {
    app.tree().contains(text)
}

#[track_caller]
fn assert_shows(app: &TestApp, text: &str) {
    assert!(has(app, text), "expected {text:?} in\n{}", app.tree());
}

/// Flushes until `text` shows (for states a held request keeps).
#[track_caller]
fn wait_for(app: &mut TestApp, text: &str) {
    for _ in 0..2000 {
        app.flush();
        if has(app, text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("{text:?} never showed in\n{}", app.tree());
}

#[test]
fn fetches_then_shows_data() {
    let clock = TestClock::new();
    let client = clock.client();
    let api = Server::new("v1");
    let mut app = app(&client, &api, Signal::new(true), one("1", Mode::Plain));
    app.flush();
    assert_shows(&app, "a: pending (fetching)");
    app.settle();
    assert_shows(&app, "a: v1:1");
    assert_eq!(api.calls(), 1);
    let state = client.get_query_state(("notes", "1")).unwrap();
    assert_eq!(state.status, Status::Success);
    assert_eq!(state.fetch_status, FetchStatus::Idle);
    assert_eq!(state.observers, 1);
    assert_eq!(
        client.get_query_data::<String>(("notes", "1")).as_deref(),
        Some("v1:1")
    );
}

#[test]
fn components_with_the_same_key_share_one_request() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let shows = Signal::new(vec![
        ("a", "1".to_owned(), Mode::Plain),
        ("b", "1".to_owned(), Mode::Plain),
        ("c", "2".to_owned(), Mode::Plain),
    ]);
    let mut app = app(&client, &api, Signal::new(true), shows);
    app.settle();
    assert_shows(&app, "a: v1:1");
    assert_shows(&app, "b: v1:1");
    assert_shows(&app, "c: v1:2");
    assert_eq!(api.calls(), 2, "one request per key");
}

#[test]
fn fresh_data_is_shown_without_fetching_and_stale_data_refetches_on_mount() {
    let clock = TestClock::new();
    let client = clock.client();
    let api = Server::new("v1");
    let visible = Signal::new(true);
    let mut app = app(&client, &api, visible, one("1", Mode::Fresh));
    app.settle();
    assert_eq!(api.calls(), 1);

    // Back to the screen within the stale time: cached, no request.
    app.update(|| visible.set(false));
    api.set(Ok("v2"));
    app.update(|| visible.set(true));
    assert_shows(&app, "a: v1:1");
    assert!(!has(&app, "fetching"), "{}", app.tree());
    app.settle();
    assert_eq!(api.calls(), 1);

    // After it: the old data at once, refetched in the background.
    app.update(|| visible.set(false));
    clock.advance(Duration::from_secs(61));
    api.hold.store(true, Ordering::SeqCst);
    app.update(|| visible.set(true));
    wait_for(&mut app, "a: v1:1 (fetching)");
    api.hold.store(false, Ordering::SeqCst);
    app.settle();
    assert_shows(&app, "a: v2:1");
    assert_eq!(api.calls(), 2);
}

#[test]
fn a_new_key_switches_query_and_keep_previous_data_bridges_the_gap() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let shows = one("1", Mode::KeepPrevious);
    let mut app = app(&client, &api, Signal::new(true), shows);
    app.settle();
    assert_shows(&app, "a: v1:1");

    api.hold.store(true, Ordering::SeqCst);
    app.update(|| shows.set(vec![("a", "2".to_owned(), Mode::KeepPrevious)]));
    wait_for(&mut app, "a: v1:1 (fetching) (placeholder)");
    api.hold.store(false, Ordering::SeqCst);
    app.settle();
    assert_shows(&app, "a: v1:2");
    assert!(!has(&app, "placeholder"), "{}", app.tree());

    // Back to the first key: cached (stale, so refetched).
    app.update(|| shows.set(vec![("a", "1".to_owned(), Mode::KeepPrevious)]));
    assert_shows(&app, "a: v1:1");
    app.settle();
    assert_eq!(api.calls(), 3);
    assert_eq!(client.get_query_state(("notes", "2")).unwrap().observers, 0);
}

#[test]
fn failures_are_retried_then_become_the_error() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    api.set(Err("down"));
    let mut app = app(&client, &api, Signal::new(true), one("1", Mode::Retry2));
    app.settle();
    assert_shows(&app, "a: error down");
    assert_eq!(api.calls(), 3, "the first attempt and two retries");
    let state = client.get_query_state(("notes", "1")).unwrap();
    assert_eq!(state.status, Status::Error);
    assert_eq!(state.failure_count, 3);
}

#[test]
fn a_refetch_that_fails_keeps_the_data() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let mut app = app(&client, &api, Signal::new(true), one("1", Mode::Plain));
    app.settle();
    api.set(Err("down"));
    app.update(|| client.invalidate("notes"));
    app.settle();
    assert_shows(&app, "a: error down");
    assert_eq!(
        client.get_query_data::<String>(("notes", "1")).as_deref(),
        Some("v1:1")
    );
}

#[test]
fn retry_when_sees_the_typed_error() {
    let r = Retry::when(|n, e: &String| e != "fatal" && n < 1);
    assert!(r.should_retry(0, &"flaky".to_owned()));
    assert!(!r.should_retry(1, &"flaky".to_owned()));
    assert!(!r.should_retry(0, &"fatal".to_owned()));
    assert!(!r.should_retry(0, &7u32), "another error type");
    let d = RetryDelay::Exponential {
        base: Duration::from_secs(1),
        max: Duration::from_secs(30),
    };
    let delays: Vec<u64> = (0..7).map(|n| d.delay(n).as_secs()).collect();
    assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
}

#[test]
fn invalidation_refetches_active_queries_and_marks_the_rest_stale() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let mut app = app(&client, &api, Signal::new(true), one("1", Mode::Fresh));
    app.settle();
    // An inactive query, cached by a prefetch.
    client.prefetch_query(options(&Api(api.clone()), "9", Mode::Fresh));
    app.settle();
    assert_eq!(api.calls(), 2);

    api.set(Ok("v2"));
    app.update(|| client.invalidate("notes"));
    app.settle();
    assert_shows(&app, "a: v2:1");
    assert_eq!(api.calls(), 3, "only the active query refetched");
    let inactive = client.get_query_state(("notes", "9")).unwrap();
    assert!(inactive.is_invalidated && inactive.is_stale);
    assert!(
        !client
            .get_query_state(("notes", "1"))
            .unwrap()
            .is_invalidated
    );

    // Other prefixes are left alone.
    app.update(|| client.invalidate("todos"));
    app.settle();
    assert_eq!(api.calls(), 3);

    app.update(|| client.invalidate_queries_with("notes", RefetchType::All));
    app.settle();
    assert_eq!(api.calls(), 5);
}

#[test]
fn set_query_data_shows_at_once_and_equal_data_does_not_re_render() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let mut app = app(&client, &api, Signal::new(true), one("1", Mode::Fresh));
    app.settle();
    let renders = api.renders();

    app.update(|| client.set_query_data(("notes", "1"), "local".to_owned()));
    assert_shows(&app, "a: local");
    assert_eq!(api.renders(), renders + 1);

    app.update(|| {
        client.update_query_data(("notes", "1"), |old: Option<&String>| {
            Some(format!("{}!", old.unwrap()))
        })
    });
    assert_shows(&app, "a: local!");

    // A refetch returning the same data: no new render.
    api.set(Ok("same"));
    app.update(|| client.set_query_data(("notes", "1"), "same:1".to_owned()));
    let renders = api.renders();
    app.update(|| client.refetch_queries("notes"));
    app.settle();
    assert_eq!(api.calls(), 2);
    // Fetching on and off again, but the data is unchanged.
    assert_eq!(api.renders(), renders + 2);
    assert_shows(&app, "a: same:1");
}

#[test]
fn select_re_renders_only_when_its_result_changes() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let renders = Arc::new(AtomicUsize::new(0));
    let (c, a, r) = (client.clone(), api.clone(), renders.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        r.fetch_add(1, Ordering::SeqCst);
        let server = a.clone();
        let len = use_query_with(
            query_options("word", move |_: &str| {
                let s = server.clone();
                async move { s.fetch("w".into()).await }
            })
            .stale_time(INFINITY)
            .select(|w: &String| w.len()),
        );
        let text = format!("len {:?}", len.data());
        ui! { Text(text) }
    });
    app.settle();
    assert_shows(&app, "len Some(4)");
    let before = renders.load(Ordering::SeqCst);
    app.update(|| client.set_query_data("word", "abcd".to_owned()));
    assert_eq!(renders.load(Ordering::SeqCst), before, "same length");
    app.update(|| client.set_query_data("word", "abcdef".to_owned()));
    assert_shows(&app, "len Some(6)");
}

#[test]
fn a_disabled_query_waits_and_refetch_still_works() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let shows = one("1", Mode::Enabled(false));
    let mut app = app(&client, &api, Signal::new(true), shows);
    app.settle();
    assert_shows(&app, "a: pending");
    assert_eq!(api.calls(), 0);

    app.update(|| shows.set(vec![("a", "1".to_owned(), Mode::Enabled(true))]));
    app.settle();
    assert_shows(&app, "a: v1:1");
    assert_eq!(api.calls(), 1);

    // Disabled again: invalidation doesn't refetch it.
    app.update(|| shows.set(vec![("a", "1".to_owned(), Mode::Enabled(false))]));
    app.update(|| client.invalidate("notes"));
    app.settle();
    assert_eq!(api.calls(), 1);
}

#[test]
fn initial_data_is_cached_and_placeholder_data_is_not() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    api.hold.store(true, Ordering::SeqCst);
    let shows = Signal::new(vec![
        ("i", "1".to_owned(), Mode::Initial),
        ("p", "2".to_owned(), Mode::Placeholder),
    ]);
    let mut app = app(&client, &api, Signal::new(true), shows);
    app.flush();
    // Initial data is stale at once (stale_time 0), so it refetches too.
    wait_for(&mut app, "i: initial (fetching)");
    wait_for(&mut app, "p: placeholder (fetching) (placeholder)");
    assert_eq!(
        client.get_query_data::<String>(("notes", "1")).as_deref(),
        Some("initial")
    );
    assert_eq!(client.get_query_data::<String>(("notes", "2")), None);
    api.hold.store(false, Ordering::SeqCst);
    app.settle();
    assert_shows(&app, "i: v1:1");
    assert_shows(&app, "p: v1:2");
}

#[test]
fn unused_data_is_collected_after_gc_time() {
    let clock = TestClock::new();
    let client = clock.client();
    let api = Server::new("v1");
    let visible = Signal::new(true);
    let mut app = app(&client, &api, visible, one("1", Mode::Gc));
    app.settle();
    app.update(|| visible.set(false));
    assert!(client.get_query_state(("notes", "1")).is_some());

    clock.advance(Duration::from_secs(9));
    app.update(|| client.invalidate("other")); // a cache operation
    assert!(client.get_query_state(("notes", "1")).is_some());

    // Used again, the clock restarts when it's dropped again.
    app.update(|| visible.set(true));
    app.settle();
    app.update(|| visible.set(false));
    clock.advance(Duration::from_secs(9));
    app.update(|| client.invalidate("other"));
    assert!(client.get_query_state(("notes", "1")).is_some());
    clock.advance(Duration::from_secs(1));
    app.update(|| client.invalidate("other"));
    assert!(
        client.get_query_state(("notes", "1")).is_none(),
        "collected"
    );
}

#[test]
fn prefetched_data_shows_at_once() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let visible = Signal::new(false);
    let mut app = app(&client, &api, visible, one("1", Mode::Fresh));
    client.prefetch_query(options(&Api(api.clone()), "1", Mode::Fresh));
    // Prefetching what's fresh does nothing.
    app.settle();
    client.prefetch_query(options(&Api(api.clone()), "1", Mode::Fresh));
    app.settle();
    assert_eq!(api.calls(), 1);
    app.update(|| visible.set(true));
    assert_shows(&app, "a: v1:1");
    app.settle();
    assert_eq!(api.calls(), 1);
}

#[test]
fn use_is_fetching_counts_running_queries() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    api.hold.store(true, Ordering::SeqCst);
    let (c, a) = (client.clone(), Api(api.clone()));
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let busy = use_is_fetching(QueryFilters::all());
        let (a1, a2) = (a.clone(), a.clone());
        ui! {
            Column(children: [
                Text("busy {busy}"),
                Show(api: a1, name: "a".to_owned(), id: "1".to_owned(), mode: Mode::Plain),
                Show(api: a2, name: "b".to_owned(), id: "2".to_owned(), mode: Mode::Plain),
            ])
        }
    });
    wait_for(&mut app, "busy 2");
    assert_eq!(client.is_fetching("notes"), 2);
    assert_eq!(client.is_fetching(QueryFilters::exact(("notes", "2"))), 1);
    api.hold.store(false, Ordering::SeqCst);
    app.settle();
    assert_shows(&app, "busy 0");
}

#[test]
fn cancel_reset_and_remove() {
    let client = TestClock::new().client();
    let api = Server::new("v1");
    let mut app = app(&client, &api, Signal::new(true), one("1", Mode::Plain));
    app.settle();

    // Cancel: the fetch stops, the data stays.
    api.hold.store(true, Ordering::SeqCst);
    app.update(|| client.refetch_queries("notes"));
    wait_for(&mut app, "a: v1:1 (fetching)");
    app.update(|| client.cancel_queries("notes"));
    assert_shows(&app, "a: v1:1");
    assert!(!has(&app, "fetching"), "{}", app.tree());
    api.hold.store(false, Ordering::SeqCst);

    // Reset: back to pending, and refetched as it's in use.
    api.set(Ok("v2"));
    app.update(|| client.reset_queries("notes"));
    assert_shows(&app, "a: pending (fetching)");
    app.settle();
    assert_shows(&app, "a: v2:1");

    // Remove: a query in use is cleared but stays; an unused one goes.
    client.prefetch_query(options(&Api(api.clone()), "9", Mode::Plain));
    app.settle();
    app.update(|| client.remove_queries("notes"));
    assert_shows(&app, "a: pending");
    assert!(client.get_query_state(("notes", "1")).is_some());
    assert!(client.get_query_state(("notes", "9")).is_none());
}

#[test]
fn key_defaults_sit_between_client_defaults_and_query_options() {
    let clock = TestClock::new();
    let client = clock.client();
    client.set_query_defaults("notes", QueryDefaults::new().stale_time(INFINITY));
    let api = Server::new("v1");
    let visible = Signal::new(true);
    let mut app = app(&client, &api, visible, one("1", Mode::Plain));
    app.settle();
    app.update(|| visible.set(false));
    clock.advance(Duration::from_secs(3600));
    app.update(|| visible.set(true));
    app.settle();
    assert_eq!(api.calls(), 1, "never stale under the key defaults");
    assert!(!client.get_query_state(("notes", "1")).unwrap().is_stale);
}

#[test]
#[should_panic(expected = "no QueryClient")]
fn use_query_without_a_client_says_what_to_do() {
    let _app = TestApp::with(|| {
        let q = use_query("x", |_| async { Ok::<u8, ()>(1) });
        let s = format!("{:?}", q.data());
        ui! { Text(s) }
    });
}
