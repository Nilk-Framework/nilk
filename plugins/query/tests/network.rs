//! Focus, network and intervals: refetching on foreground and reconnect,
//! fetches and mutations paused offline, and refetch intervals.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nilk::prelude::*;
use nilk::task::sleep;
use nilk_query::testing::TestClock;
use nilk_query::*;
use nilk_test::{MockPlatform, TestApp};

/// A fake server, shared with the futures on the task pool.
#[derive(Default)]
struct Server {
    reads: AtomicUsize,
    fail: AtomicBool,
    log: Mutex<Vec<String>>,
}

impl Server {
    fn new() -> Arc<Server> {
        Arc::new(Server::default())
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn fail(&self, on: bool) {
        self.fail.store(on, Ordering::SeqCst);
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    async fn read(self: Arc<Self>) -> Result<String, String> {
        let n = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        sleep(Duration::from_millis(1)).await;
        if self.fail.load(Ordering::SeqCst) {
            Err(format!("failed {n}"))
        } else {
            Ok(format!("read {n}"))
        }
    }

    async fn send(self: Arc<Self>, note: String) -> Result<String, String> {
        self.log.lock().unwrap().push(format!("send {note}"));
        sleep(Duration::from_millis(1)).await;
        Ok(format!("saved {note}"))
    }
}

fn read_options(server: &Arc<Server>) -> QueryOptions<&'static str, String, String> {
    let server = server.clone();
    query_options("notes", move |_| server.clone().read())
}

fn describe(q: Query<String, String>) -> String {
    let mut s = match q.status() {
        QueryStatus::Pending => "pending".to_owned(),
        QueryStatus::Error(e) => format!("error {e}"),
        QueryStatus::Success(d) => d,
    };
    match q.fetch_status() {
        FetchStatus::Fetching => s.push_str(" (fetching)"),
        FetchStatus::Paused => s.push_str(" (paused)"),
        FetchStatus::Idle => {}
    }
    if q.is_loading() {
        s.push_str(" (loading)");
    }
    s
}

type Make = std::rc::Rc<dyn Fn() -> QueryOptions<&'static str, String, String>>;

/// Props for [`Show`]: compared by pointer.
#[derive(Clone)]
struct MakeProp(Make);
impl PartialEq for MakeProp {
    fn eq(&self, other: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Show(make: MakeProp) -> Widget {
    let text = describe(use_query_with((make.0)()));
    ui! { Text(text) }
}

/// An app showing the query `make` returns, with a Hide button that
/// unmounts it.
fn app_with(
    client: &QueryClient,
    make: impl Fn() -> QueryOptions<&'static str, String, String> + 'static,
) -> TestApp {
    let client = client.clone();
    let make = MakeProp(std::rc::Rc::new(make));
    TestApp::with(move || {
        provide_query_client(client.clone());
        let shown = use_signal(|| true);
        let make = make.clone();
        ui! {
            Column(children: [
                if shown.get() { Show(make: make) } else { Text("hidden") },
                Button(label: "Hide", on_pressed: move |_| shown.set(false)),
            ])
        }
    })
}

#[track_caller]
fn assert_shows(app: &TestApp, text: &str) {
    let tree = app.tree();
    assert!(tree.contains(text), "expected {text:?} in\n{tree}");
}

/// Flushes until `done` or 2 seconds pass, for tests where a task keeps
/// running (an interval), so `settle` wouldn't return.
fn flush_until(app: &mut TestApp, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !done() {
        assert!(Instant::now() < deadline, "timed out\n{}", app.tree());
        std::thread::sleep(Duration::from_millis(2));
        app.flush();
    }
}

// ---------------------------------------------------------------------------
// Offline

#[test]
fn offline_a_query_is_paused_not_loading_and_fetches_on_reconnect() {
    let client = TestClock::new().client();
    client.set_online(false);
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || read_options(&s));
    app.settle();
    assert_shows(&app, "pending (paused)");
    assert_eq!(server.reads(), 0);
    let state = client.get_query_state("notes").unwrap();
    assert_eq!(state.fetch_status, FetchStatus::Paused);
    assert_eq!(client.is_fetching(QueryFilters::all()), 0);
    assert_eq!(
        client
            .queries(QueryFilters::all().fetch_status(FetchStatus::Paused))
            .len(),
        1
    );

    client.set_online(true);
    app.settle();
    assert_shows(&app, "read 1");
    // Resuming is the reconnect refetch: one read, not two.
    assert_eq!(server.reads(), 1);
}

#[test]
fn network_mode_always_fetches_offline() {
    let client = TestClock::new().client();
    client.set_online(false);
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || {
        read_options(&s).network_mode(NetworkMode::Always)
    });
    app.settle();
    assert_shows(&app, "read 1");
}

#[test]
fn offline_first_tries_once_then_pauses_its_retries() {
    let client = TestClock::new().client();
    client.set_online(false);
    let server = Server::new();
    server.fail(true);
    let s = server.clone();
    let mut app = app_with(&client, move || {
        read_options(&s)
            .network_mode(NetworkMode::OfflineFirst)
            .retry(Retry::Count(3))
            .retry_delay(RetryDelay::Fixed(Duration::ZERO))
    });
    app.settle();
    // The first attempt ran and failed; the retry waits for the network.
    assert_eq!(server.reads(), 1);
    assert_shows(&app, "pending (paused)");

    server.fail(false);
    client.set_online(true);
    app.settle();
    assert_shows(&app, "read 2");
    assert_eq!(server.reads(), 2);
}

#[test]
fn a_retry_due_while_offline_waits_for_the_network() {
    let client = TestClock::new().client();
    let server = Server::new();
    server.fail(true);
    let s = server.clone();
    let c = client.clone();
    let mut app = app_with(&client, move || {
        let c = c.clone();
        read_options(&s)
            .retry(Retry::Count(3))
            .retry_delay(RetryDelay::Fn(
                // The connection drops as the first attempt fails.
                std::rc::Rc::new(move |_| {
                    c.set_online(false);
                    Duration::ZERO
                }),
            ))
    });
    app.settle();
    assert_eq!(server.reads(), 1);
    assert_shows(&app, "pending (paused)");

    server.fail(false);
    client.set_online(true);
    app.settle();
    assert_shows(&app, "read 2");
}

// ---------------------------------------------------------------------------
// Reconnect and foreground

#[test]
fn reconnecting_refetches_stale_queries_in_use() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || read_options(&s));
    app.settle();
    assert_shows(&app, "read 1");

    client.set_online(false);
    client.set_online(true);
    app.settle();
    assert_shows(&app, "read 2");

    // Not when the query is no longer used.
    app.press_button("Hide");
    app.settle();
    client.set_online(false);
    client.set_online(true);
    app.settle();
    assert_eq!(server.reads(), 2);
}

#[test]
fn reconnecting_leaves_fresh_data_unless_asked() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || {
        read_options(&s).stale_time(Duration::from_secs(60))
    });
    app.settle();
    client.set_online(false);
    client.set_online(true);
    app.settle();
    assert_eq!(server.reads(), 1);
    drop(app);

    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || {
        read_options(&s)
            .stale_time(Duration::from_secs(60))
            .refetch_on_reconnect(Refetch::Always)
    });
    app.settle();
    client.set_online(false);
    client.set_online(true);
    app.settle();
    assert_eq!(server.reads(), 2);
}

#[test]
fn coming_to_the_foreground_refetches_stale_queries() {
    let clock = TestClock::new();
    let client = clock.client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || {
        read_options(&s).stale_time(Duration::from_secs(60))
    });
    app.settle();

    // Fresh: back from the background, nothing is fetched.
    app.set_app_state(AppState::Background);
    app.set_app_state(AppState::Active);
    app.settle();
    assert_eq!(server.reads(), 1);
    assert!(client.is_focused());

    // A dialog over the app (inactive, then active) isn't leaving it,
    // even with stale data.
    clock.advance(Duration::from_secs(61));
    app.set_app_state(AppState::Inactive);
    assert!(client.is_focused());
    app.set_app_state(AppState::Active);
    app.settle();
    assert_eq!(server.reads(), 1);

    // Stale, back from the background: refetched.
    app.set_app_state(AppState::Inactive);
    app.set_app_state(AppState::Background);
    assert!(!client.is_focused());
    app.set_app_state(AppState::Inactive);
    app.set_app_state(AppState::Active);
    app.settle();
    assert_shows(&app, "read 2");
}

#[test]
fn foreground_refetch_can_be_turned_off_and_skips_disabled_queries() {
    for options in [
        (|q: QueryOptions<_, _, _>| q.refetch_on_foreground(Refetch::Never))
            as fn(QueryOptions<&'static str, String, String>) -> _,
        |q| q.enabled(false),
    ] {
        let client = TestClock::new().client();
        let server = Server::new();
        let s = server.clone();
        let mut app = app_with(&client, move || options(read_options(&s)));
        app.settle();
        let before = server.reads();
        app.set_app_state(AppState::Background);
        app.set_app_state(AppState::Active);
        app.settle();
        assert_eq!(server.reads(), before);
    }
}

#[test]
fn client_defaults_apply_to_foreground_refetches() {
    let client = TestClock::new().client().default_options(
        QueryDefaults::new()
            .retry(Retry::Never)
            .gc_time(INFINITY)
            .refetch_on_foreground(Refetch::Never),
    );
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || read_options(&s));
    app.settle();
    app.set_app_state(AppState::Background);
    app.set_app_state(AppState::Active);
    app.settle();
    assert_eq!(server.reads(), 1);
}

// ---------------------------------------------------------------------------
// Intervals

#[test]
fn an_interval_refetches_while_used_and_in_the_foreground() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || {
        read_options(&s).refetch_interval(Duration::from_millis(10))
    });
    flush_until(&mut app, || server.reads() >= 3);

    // In the background the interval stops: no task is left, so the app
    // settles.
    app.set_app_state(AppState::Background);
    app.settle();
    let reads = server.reads();
    std::thread::sleep(Duration::from_millis(40));
    app.settle();
    assert_eq!(server.reads(), reads);

    // Back in the foreground it starts again.
    app.set_app_state(AppState::Active);
    flush_until(&mut app, || server.reads() >= reads + 2);

    // And stops when no component uses the query.
    app.press_button("Hide");
    app.settle();
    let reads = server.reads();
    std::thread::sleep(Duration::from_millis(40));
    app.settle();
    assert_eq!(server.reads(), reads);
}

#[test]
fn an_interval_can_run_in_the_background() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || {
        read_options(&s)
            .refetch_interval(Duration::from_millis(10))
            .refetch_interval_in_background(true)
    });
    app.flush();
    app.set_app_state(AppState::Background);
    flush_until(&mut app, || server.reads() >= 3);
    app.press_button("Hide");
    app.settle();
}

// ---------------------------------------------------------------------------
// Mutations

#[test]
fn mutations_started_offline_wait_and_go_in_order_on_reconnect() {
    let client = TestClock::new().client();
    client.set_online(false);
    let server = Server::new();
    let s = server.clone();
    let c = client.clone();
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let s = s.clone();
        let m = use_mutation_with(
            mutation_options(move |note: String| s.clone().send(note)).scope("notes"),
        );
        let next = use_signal(|| b'a');
        let text = match m.status() {
            MutationStatus::Idle => "idle".to_owned(),
            MutationStatus::Pending if m.is_paused() => "paused".to_owned(),
            MutationStatus::Pending => "pending".to_owned(),
            MutationStatus::Error(e) => format!("error {e}"),
            MutationStatus::Success(d) => d,
        };
        ui! {
            Column(children: [
                Text(text),
                Button(label: "Save", on_pressed: move |_| {
                    let c = next.get();
                    next.set(c + 1);
                    m.mutate((c as char).to_string());
                }),
            ])
        }
    });
    app.press_button("Save");
    app.press_button("Save");
    app.settle();
    assert_shows(&app, "paused");
    assert!(server.log().is_empty());
    let all = client.mutations(MutationFilters::all());
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|m| m.is_paused));
    assert_eq!(client.is_mutating(MutationFilters::all()), 2);

    client.set_online(true);
    app.settle();
    assert_eq!(server.log(), ["send a", "send b"]);
    assert_shows(&app, "saved b");
}

#[test]
fn mutations_with_network_mode_always_are_sent_offline() {
    let client = TestClock::new().client();
    client.set_online(false);
    let server = Server::new();
    let s = server.clone();
    let c = client.clone();
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let s = s.clone();
        let m = use_mutation_with(
            mutation_options(move |note: String| s.clone().send(note))
                .network_mode(NetworkMode::Always),
        );
        ui! { Button(label: "Save", on_pressed: move |_| m.mutate("x".to_owned())) }
    });
    app.press_button("Save");
    app.settle();
    assert_eq!(server.log(), ["send x"]);
}

// ---------------------------------------------------------------------------
// The native network status

#[test]
fn provide_query_client_follows_the_network_plugin() {
    let native = MockPlatform::install();
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move || read_options(&s));
    app.settle();
    assert!(native.listening("nilk.network", "change"));
    assert_shows(&app, "read 1");

    let status = |online: bool| nilk_network::NetworkStatus {
        online,
        connection: if online {
            nilk_network::Connection::Wifi
        } else {
            nilk_network::Connection::None
        },
        metered: false,
    };
    native.emit("nilk.network", "change", &status(false));
    app.settle();
    assert!(!client.is_online());
    client.invalidate("notes");
    app.settle();
    assert_shows(&app, "read 1 (paused)");

    native.emit("nilk.network", "change", &status(true));
    app.settle();
    assert!(client.is_online());
    assert_shows(&app, "read 2");
    assert_eq!(server.reads(), 2);
}
