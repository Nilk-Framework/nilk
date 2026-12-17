//! Mutations on the mock backend: results, callbacks, optimistic updates,
//! scopes, the counting hooks and cache events.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nilk::prelude::*;
use nilk::task::sleep;
use nilk_query::testing::TestClock;
use nilk_query::*;
use nilk_test::TestApp;

/// A fake server: a list of notes, which mutations add to.
#[derive(Default)]
struct Server {
    sends: AtomicUsize,
    reads: AtomicUsize,
    /// Held sends wait until it's cleared.
    hold: AtomicBool,
    fail: AtomicBool,
    notes: Mutex<Vec<String>>,
    log: Mutex<Vec<String>>,
}

impl Server {
    fn new() -> Arc<Server> {
        let s = Arc::new(Server::default());
        s.notes.lock().unwrap().push("a".to_owned());
        s
    }

    fn sends(&self) -> usize {
        self.sends.load(Ordering::SeqCst)
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn hold(&self, on: bool) {
        self.hold.store(on, Ordering::SeqCst);
    }

    fn fail(&self, on: bool) {
        self.fail.store(on, Ordering::SeqCst);
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    async fn add(self: Arc<Self>, note: String) -> Result<String, String> {
        self.sends.fetch_add(1, Ordering::SeqCst);
        self.log.lock().unwrap().push(format!("start {note}"));
        while self.hold.load(Ordering::SeqCst) {
            sleep(Duration::from_millis(1)).await;
        }
        sleep(Duration::from_millis(1)).await;
        self.log.lock().unwrap().push(format!("end {note}"));
        if self.fail.load(Ordering::SeqCst) {
            return Err(format!("failed {note}"));
        }
        self.notes.lock().unwrap().push(note.clone());
        Ok(format!("saved {note}"))
    }

    async fn list(self: Arc<Self>) -> Result<Vec<String>, String> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        sleep(Duration::from_millis(1)).await;
        Ok(self.notes.lock().unwrap().clone())
    }
}

#[derive(Clone)]
struct Api(Arc<Server>);
impl PartialEq for Api {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

type Log = Rc<RefCell<Vec<String>>>;

fn describe(m: Mutation<String, String, String>) -> String {
    let mut s = match m.status() {
        MutationStatus::Idle => "idle".to_owned(),
        MutationStatus::Pending => format!("pending {}", m.variables().unwrap_or_default()),
        MutationStatus::Error(e) => format!("error {e}"),
        MutationStatus::Success(d) => format!("success {d}"),
    };
    if m.is_paused() {
        s.push_str(" (paused)");
    }
    s
}

fn notes_query(server: &Arc<Server>) -> QueryOptions<&'static str, Vec<String>, String> {
    let server = server.clone();
    query_options("notes", move |_| server.clone().list())
}

fn has(app: &TestApp, text: &str) -> bool {
    app.tree().contains(text)
}

#[track_caller]
fn assert_shows(app: &TestApp, text: &str) {
    assert!(has(app, text), "expected {text:?} in\n{}", app.tree());
}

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

/// An app with one mutation, its state, and Save / Reset buttons. Each
/// Save sends "b", "c", ...
fn app_with(
    client: &QueryClient,
    make: impl Fn(&QueryClient) -> MutationOptions<String, String, String, ()> + 'static,
) -> TestApp {
    let client = client.clone();
    TestApp::with(move || {
        provide_query_client(client.clone());
        let m = use_mutation_with(make(&client));
        let next = use_signal(|| b'b');
        let text = format!("m: {}", describe(m));
        ui! {
            Column(children: [
                Text(text),
                Button(label: "Save", on_pressed: move |_| {
                    let c = next.get();
                    next.set(c + 1);
                    m.mutate((c as char).to_string());
                }),
                Button(label: "Reset", on_pressed: move |_| m.reset()),
            ])
        }
    })
}

fn sends_to(
    server: &Arc<Server>,
) -> impl Fn(&QueryClient) -> MutationOptions<String, String, String, ()> + use<> {
    let server = server.clone();
    move |_| {
        let server = server.clone();
        mutation_options(move |note: String| server.clone().add(note))
    }
}

#[test]
fn mutate_shows_pending_then_the_result() {
    let client = TestClock::new().client();
    let server = Server::new();
    let mut app = app_with(&client, sends_to(&server));
    assert_shows(&app, "m: idle");
    server.hold(true);
    app.press_button("Save");
    app.flush();
    assert_shows(&app, "m: pending b");
    assert_eq!(client.is_mutating(MutationFilters::all()), 1);
    server.hold(false);
    app.settle();
    assert_shows(&app, "m: success saved b");
    assert_eq!(client.is_mutating(MutationFilters::all()), 0);
    assert_eq!(server.sends(), 1);

    app.press_button("Reset");
    app.flush();
    assert_shows(&app, "m: idle");
}

#[test]
fn a_failed_mutation_is_not_retried_by_default() {
    let client = TestClock::new().client();
    let server = Server::new();
    server.fail(true);
    let mut app = app_with(&client, sends_to(&server));
    app.press_button("Save");
    app.settle();
    assert_shows(&app, "m: error failed b");
    assert_eq!(server.sends(), 1);
}

#[test]
fn retries_use_the_options_then_the_key_defaults() {
    let client = TestClock::new().client();
    let server = Server::new();
    server.fail(true);
    let s = server.clone();
    let mut app = app_with(&client, move |_| {
        let s = s.clone();
        mutation_options(move |note: String| s.clone().add(note))
            .retry(Retry::Count(2))
            .retry_delay(RetryDelay::Fixed(Duration::ZERO))
    });
    app.press_button("Save");
    app.settle();
    assert_shows(&app, "m: error failed b");
    assert_eq!(server.sends(), 3);
    let state = &client.mutations(MutationFilters::all())[0];
    assert_eq!(state.failure_count, 3);
    assert_eq!(
        state.error::<String>().map(String::as_str),
        Some("failed b")
    );
    drop(app);

    // Defaults by key prefix.
    let client = TestClock::new().client();
    client.set_mutation_defaults(
        "save",
        MutationDefaults::new()
            .retry(Retry::Count(1))
            .retry_delay(RetryDelay::Fixed(Duration::ZERO)),
    );
    let server = Server::new();
    server.fail(true);
    let s = server.clone();
    let mut app = app_with(&client, move |_| {
        let s = s.clone();
        mutation_options(move |note: String| s.clone().add(note)).mutation_key(("save", "note"))
    });
    app.press_button("Save");
    app.settle();
    assert_eq!(server.sends(), 2);
}

#[test]
fn on_success_invalidates_the_queries_it_changed() {
    let client = TestClock::new().client();
    let server = Server::new();
    let (c, s) = (client.clone(), server.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let notes = use_query_with(notes_query(&s));
        let s2 = s.clone();
        let client = use_query_client();
        let add = use_mutation_with(
            mutation_options(move |note: String| s2.clone().add(note))
                .on_success(move |_, _, _| client.invalidate("notes")),
        );
        let text = format!("notes: {}", notes.data().unwrap_or_default().join(","));
        ui! {
            Column(children: [
                Text(text),
                Button(label: "Add", on_pressed: move |_| add.mutate("b".to_owned())),
            ])
        }
    });
    app.settle();
    assert_shows(&app, "notes: a");
    assert_eq!(server.reads(), 1);
    app.press_button("Add");
    app.settle();
    assert_shows(&app, "notes: a,b");
    assert_eq!(server.reads(), 2);
}

/// The notes screen of the docs: an optimistic add, rolled back on error.
fn optimistic_app(client: &QueryClient, server: &Arc<Server>) -> TestApp {
    let (c, s) = (client.clone(), server.clone());
    TestApp::with(move || {
        provide_query_client(c.clone());
        let notes = use_query_with(notes_query(&s));
        let s2 = s.clone();
        let client = use_query_client();
        let (c1, c2, c3) = (client.clone(), client.clone(), client.clone());
        let add = use_mutation_with(
            mutation_options(move |note: String| s2.clone().add(note))
                .on_mutate(move |note: &String| {
                    c1.cancel_queries("notes");
                    let before = c1.get_query_data::<Vec<String>>("notes");
                    c1.update_query_data("notes", |old: Option<&Vec<String>>| {
                        let mut list = old.cloned().unwrap_or_default();
                        list.push(format!("{note}?"));
                        Some(list)
                    });
                    before
                })
                .on_error(move |_, _, before| {
                    if let Some(before) = before {
                        c2.set_query_data("notes", before.clone());
                    }
                })
                .on_settled(move |_, _, _| c3.invalidate("notes")),
        );
        let text = format!("notes: {}", notes.data().unwrap_or_default().join(","));
        ui! {
            Column(children: [
                Text(text),
                Button(label: "Add", on_pressed: move |_| add.mutate("b".to_owned())),
            ])
        }
    })
}

#[test]
fn an_optimistic_update_shows_at_once_and_is_replaced_by_the_server_data() {
    let client = TestClock::new().client();
    let server = Server::new();
    let mut app = optimistic_app(&client, &server);
    app.settle();
    server.hold(true);
    app.press_button("Add");
    app.flush();
    assert_shows(&app, "notes: a,b?");
    server.hold(false);
    app.settle();
    assert_shows(&app, "notes: a,b");
    assert!(!has(&app, "b?"));
}

#[test]
fn an_optimistic_update_is_rolled_back_when_the_mutation_fails() {
    let client = TestClock::new().client();
    let server = Server::new();
    server.fail(true);
    let mut app = optimistic_app(&client, &server);
    app.settle();
    server.hold(true);
    app.press_button("Add");
    app.flush();
    assert_shows(&app, "notes: a,b?");
    server.hold(false);
    app.settle();
    assert_shows(&app, "notes: a");
    assert!(!has(&app, "b?"), "{}", app.tree());
    assert_eq!(
        client.get_query_data::<Vec<String>>("notes"),
        Some(vec!["a".to_owned()])
    );
}

#[test]
fn callbacks_run_in_order_with_the_context() {
    let log: Log = Rc::default();
    let push = |log: &Log, s: String| log.borrow_mut().push(s);
    let (l1, l2) = (log.clone(), log.clone());
    let client = TestClock::new()
        .client()
        .on_mutation_success(move |m, d| {
            push(
                &l1,
                format!(
                    "client success {} {:?}",
                    m.variables::<String>().unwrap(),
                    d.downcast_ref::<String>()
                ),
            )
        })
        .on_mutation_settled(move |m, _| push(&l2, format!("client settled {:?}", m.status)));
    let server = Server::new();
    let (c, s, log2) = (client.clone(), server.clone(), log.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let s = s.clone();
        let (l1, l2, l3, l4) = (log2.clone(), log2.clone(), log2.clone(), log2.clone());
        let m = use_mutation_with(
            mutation_options(move |note: String| s.clone().add(note))
                .on_success(move |d, v, _: &()| push(&l1, format!("success {d} {v}")))
                .on_mutate(move |v: &String| {
                    push(&l2, format!("mutate {v}"));
                    7
                })
                .on_error(move |_, _, _| unreachable!())
                .on_settled(move |r, _, ctx: &i32| {
                    push(&l3, format!("settled {:?} {ctx}", r.is_ok()))
                }),
        );
        let l4 = l4.clone();
        ui! {
            Button(label: "Save", on_pressed: move |_| {
                let (a, b) = (l4.clone(), l4.clone());
                m.mutate_with(
                    "b".to_owned(),
                    MutateCallbacks::new()
                        .on_success(move |d, _| push(&a, format!("call success {d}")))
                        .on_settled(move |_, _| push(&b, "call settled".to_owned())),
                );
            })
        }
    });
    app.press_button("Save");
    app.settle();
    assert_eq!(
        *log.borrow(),
        [
            "mutate b",
            "client success b Some(\"saved b\")",
            "success saved b b",
            "client settled Pending",
            "settled true 7",
            "call success saved b",
            "call settled",
        ]
    );
}

#[test]
fn mutations_in_a_scope_run_one_at_a_time() {
    let client = TestClock::new().client();
    let server = Server::new();
    let s = server.clone();
    let mut app = app_with(&client, move |_| {
        let s = s.clone();
        mutation_options(move |note: String| s.clone().add(note)).scope("notes")
    });
    server.hold(true);
    app.press_button("Save");
    app.press_button("Save");
    app.flush();
    std::thread::sleep(Duration::from_millis(20));
    app.flush();
    assert_shows(&app, "m: pending c (paused)");
    assert_eq!(server.sends(), 1);
    let all = client.mutations(MutationFilters::all());
    assert_eq!(
        all.iter().map(|m| m.is_paused).collect::<Vec<_>>(),
        [false, true]
    );
    server.hold(false);
    app.settle();
    assert_shows(&app, "m: success saved c");
    assert_eq!(server.log(), ["start b", "end b", "start c", "end c"]);
}

#[test]
fn mutations_without_a_scope_run_together() {
    let client = TestClock::new().client();
    let server = Server::new();
    let mut app = app_with(&client, sends_to(&server));
    server.hold(true);
    app.press_button("Save");
    app.press_button("Save");
    for _ in 0..2000 {
        app.flush();
        if server.sends() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(server.sends(), 2);
    assert_eq!(client.is_mutating(MutationFilters::all()), 2);
    server.hold(false);
    app.settle();
    assert_eq!(client.is_mutating(MutationFilters::all()), 0);
}

#[component]
fn Saver(api: Api, log: LogProp) -> Widget {
    let server = api.0.clone();
    let l = log.0.clone();
    let m = use_mutation_with(
        mutation_options(move |note: String| server.clone().add(note))
            .on_success(move |d, _, _| l.borrow_mut().push(format!("success {d}"))),
    );
    let count = use_signal(|| b'b');
    let log = log.0.clone();
    ui! {
        Button(label: "Save", on_pressed: move |_| {
            let c = count.get();
            count.set(c + 1);
            let l = log.clone();
            m.mutate_with(
                (c as char).to_string(),
                MutateCallbacks::new().on_success(move |d, _| l.borrow_mut().push(format!("call {d}"))),
            );
        })
    }
}

#[derive(Clone)]
struct LogProp(Log);
impl PartialEq for LogProp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

fn saver_app(
    client: &QueryClient,
    server: &Arc<Server>,
    log: &Log,
    visible: Signal<bool>,
) -> TestApp {
    let (c, api, log) = (client.clone(), Api(server.clone()), LogProp(log.clone()));
    TestApp::with(move || {
        provide_query_client(c.clone());
        let children: Vec<Widget> = if visible.get() {
            let (api, log) = (api.clone(), log.clone());
            vec![ui! { Saver(api: api, log: log) }]
        } else {
            Vec::new()
        };
        ui! { Column(children: children) }
    })
}

#[test]
fn a_mutation_outlives_its_component_but_its_call_callbacks_do_not() {
    let client = TestClock::new().client();
    let server = Server::new();
    let log: Log = Rc::default();
    let visible = Signal::new(true);
    let mut app = saver_app(&client, &server, &log, visible);
    server.hold(true);
    app.press_button("Save");
    app.flush();
    visible.set(false);
    app.flush();
    server.hold(false);
    app.settle();
    assert_eq!(*log.borrow(), ["success saved b"]);
    assert_eq!(server.notes.lock().unwrap().as_slice(), ["a", "b"]);
    let state = &client.mutations(MutationFilters::all())[0];
    assert_eq!(state.status, MutationStatusKind::Success);
}

#[test]
fn call_callbacks_run_for_the_latest_call_only() {
    let client = TestClock::new().client();
    let server = Server::new();
    let log: Log = Rc::default();
    let mut app = saver_app(&client, &server, &log, Signal::new(true));
    server.hold(true);
    app.press_button("Save");
    app.press_button("Save");
    app.flush();
    server.hold(false);
    app.settle();
    let mut got = log.borrow().clone();
    got.sort();
    assert_eq!(got, ["call saved c", "success saved b", "success saved c"]);
}

#[test]
fn counting_hooks_and_mutation_state_follow_pending_mutations() {
    let client = TestClock::new().client();
    let server = Server::new();
    let (c, s) = (client.clone(), server.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let s = s.clone();
        let m = use_mutation_with(
            mutation_options(move |note: String| s.clone().add(note))
                .mutation_key(("notes", "add")),
        );
        let busy = use_is_mutating("notes");
        let other = use_is_mutating("users");
        let adding = use_mutation_state(
            MutationFilters::key("notes").status(MutationStatusKind::Pending),
            |m| m.variables::<String>().cloned().unwrap(),
        );
        let next = use_signal(|| b'b');
        let text = format!("busy: {busy}/{other} adding: [{}]", adding.join(","));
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
    assert_shows(&app, "busy: 0/0 adding: []");
    server.hold(true);
    app.press_button("Save");
    app.press_button("Save");
    app.flush();
    assert_shows(&app, "busy: 2/0 adding: [b,c]");
    server.hold(false);
    app.settle();
    assert_shows(&app, "busy: 0/0 adding: []");
}

#[test]
fn mutate_async_resolves_with_the_result() {
    let client = TestClock::new().client();
    let server = Server::new();
    let (c, s) = (client.clone(), server.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let s = s.clone();
        let m = use_mutation(move |note: String| s.clone().add(note));
        let out = use_signal(String::new);
        let text = format!("out: {}", out.get());
        ui! {
            Column(children: [
                Text(text),
                Button(label: "Save", on_pressed: move |_| {
                    nilk::spawn_then(m.mutate_async("b".to_owned()), move |r: Result<String, String>| {
                        out.set(format!("{r:?}"))
                    });
                }),
            ])
        }
    });
    app.press_button("Save");
    wait_for(&mut app, r#"out: Ok(\"saved b\")"#);
    app.settle();
}

#[test]
fn cache_events_and_global_query_callbacks() {
    let errors: Log = Rc::default();
    let e2 = errors.clone();
    let client = TestClock::new().client().on_query_error(move |key, e| {
        e2.borrow_mut()
            .push(format!("{key} {:?}", e.downcast_ref::<String>()))
    });
    let events: Rc<RefCell<Vec<CacheEvent>>> = Rc::default();
    let ev = events.clone();
    let sub = client.subscribe(move |e| ev.borrow_mut().push(e.clone()));
    let server = Server::new();
    let (c, s) = (client.clone(), server.clone());
    let mut app = TestApp::with(move || {
        provide_query_client(c.clone());
        let _q = use_query("broken", |_| async { Err::<String, _>("down".to_owned()) });
        let s = s.clone();
        let m = use_mutation(move |note: String| s.clone().add(note));
        ui! { Button(label: "Save", on_pressed: move |_| m.mutate("b".to_owned())) }
    });
    app.settle();
    app.press_button("Save");
    app.settle();
    assert_eq!(*errors.borrow(), ["[\"broken\"] Some(\"down\")"]);
    let got = events.borrow().clone();
    let broken = QueryKey::new("broken");
    assert!(
        got.contains(&CacheEvent::QueryAdded(broken.clone())),
        "{got:?}"
    );
    assert!(got.contains(&CacheEvent::QueryUpdated(broken)), "{got:?}");
    let id = client.mutations(MutationFilters::all())[0].id;
    assert!(got.contains(&CacheEvent::MutationAdded(id)), "{got:?}");
    assert!(got.contains(&CacheEvent::MutationUpdated(id)), "{got:?}");

    client.unsubscribe(sub);
    let before = events.borrow().len();
    client.invalidate("broken");
    app.settle();
    assert_eq!(events.borrow().len(), before);
}

#[test]
fn finished_mutations_are_collected_once_no_component_shows_them() {
    let clock = TestClock::new();
    let client = clock.client();
    client.set_default_mutation_options(MutationDefaults::new().gc_time(Duration::from_secs(10)));
    let removed: Rc<RefCell<Vec<CacheEvent>>> = Rc::default();
    let r = removed.clone();
    client.subscribe(move |e| {
        if matches!(e, CacheEvent::MutationRemoved(_)) {
            r.borrow_mut().push(e.clone())
        }
    });
    let server = Server::new();
    let log: Log = Rc::default();
    let visible = Signal::new(true);
    let mut app = saver_app(&client, &server, &log, visible);
    app.press_button("Save");
    app.settle();
    clock.advance(Duration::from_secs(60));
    assert_eq!(client.mutations(MutationFilters::all()).len(), 1, "shown");

    visible.set(false);
    app.settle();
    clock.advance(Duration::from_secs(9));
    assert_eq!(client.mutations(MutationFilters::all()).len(), 1);
    clock.advance(Duration::from_secs(2));
    assert!(client.mutations(MutationFilters::all()).is_empty());
    assert_eq!(removed.borrow().len(), 1);
    app.settle();
}

#[test]
fn clear_forgets_finished_mutations() {
    let client = TestClock::new().client();
    let server = Server::new();
    let mut app = app_with(&client, sends_to(&server));
    app.press_button("Save");
    app.settle();
    assert_shows(&app, "m: success saved b");
    client.clear();
    app.flush();
    assert_shows(&app, "m: idle");
    assert!(client.mutations(MutationFilters::all()).is_empty());
}
