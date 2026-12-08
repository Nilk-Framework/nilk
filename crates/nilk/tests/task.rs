//! Async tasks, `use_future` and `use_resource`, on the mock backend.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use nilk::prelude::*;
use nilk::task::sleep;
use nilk_test::TestApp;

async fn double(n: u32) -> Result<u32, String> {
    sleep(Duration::from_millis(5)).await;
    if n == 0 {
        Err("zero".into())
    } else {
        Ok(n * 2)
    }
}

fn show<T: std::fmt::Debug>(r: ResourceState<T, String>) -> String {
    match r {
        ResourceState::Loading => "loading".into(),
        ResourceState::Ready(v) => format!("ready {v:?}"),
        ResourceState::Failed(e) => format!("failed {e}"),
    }
}

#[test]
fn resource_loads_then_shows_data() {
    let mut app = TestApp::with(|| {
        let r = use_resource(21u32, double);
        let s = show(r.state());
        ui! { Text(s) }
    });
    assert!(app.tree().contains("loading"), "{}", app.tree());
    app.settle();
    assert!(app.tree().contains("ready 42"), "{}", app.tree());
}

#[test]
fn resource_reports_errors() {
    let mut app = TestApp::with(|| {
        let r = use_resource(0u32, double);
        let s = show(r.state());
        ui! { Text(s) }
    });
    app.settle();
    assert!(app.tree().contains("failed zero"), "{}", app.tree());
}

#[test]
fn resource_refetches_when_deps_change_and_drops_stale_results() {
    let id = Signal::new(1u32);
    let fetches = Arc::new(AtomicUsize::new(0));
    let f = fetches.clone();
    let mut app = TestApp::with(move || {
        let f = f.clone();
        let r = use_resource(id.get(), move |n| {
            f.fetch_add(1, Ordering::SeqCst);
            async move {
                // The first fetch is slow: its result arrives after the
                // second one's and must not replace it.
                if n == 1 {
                    sleep(Duration::from_millis(200)).await;
                }
                Ok::<_, String>(n * 10)
            }
        });
        let s = show(r.state());
        let old = r.data().unwrap_or(0);
        ui! { Text("{s} (was {old})") }
    });
    app.update(|| id.set(2));
    app.settle();
    assert!(app.tree().contains("ready 20"), "{}", app.tree());
    assert_eq!(fetches.load(Ordering::SeqCst), 2);

    // Data stays visible while the next fetch runs.
    app.update(|| id.set(3));
    assert!(app.tree().contains("loading (was 20)"), "{}", app.tree());
    app.settle();
    assert!(app.tree().contains("ready 30"), "{}", app.tree());

    // Same deps: no fetch.
    app.update(|| id.set(3));
    app.settle();
    assert_eq!(fetches.load(Ordering::SeqCst), 3);
}

#[test]
fn resource_refetch_runs_again() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let mut app = TestApp::with(move || {
        let c = c.clone();
        let r = use_resource((), move |()| {
            let n = c.fetch_add(1, Ordering::SeqCst) as u32;
            async move { Ok::<_, String>(n) }
        });
        let s = show(r.state());
        ui! {
            Column(children: [
                Text(s),
                Button(label: "again", on_pressed: move |_| r.refetch()),
            ])
        }
    });
    app.settle();
    assert!(app.tree().contains("ready 0"), "{}", app.tree());
    app.press_button("again");
    app.settle();
    assert!(app.tree().contains("ready 1"), "{}", app.tree());
}

/// Sets its flag when dropped: tells whether a future was dropped.
struct DropFlag(Arc<AtomicBool>);
impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn tasks_are_cancelled_when_their_component_unmounts() {
    let dropped = Arc::new(AtomicBool::new(false));
    let applied = std::rc::Rc::new(std::cell::Cell::new(false));
    let visible = Signal::new(true);
    let (d, a) = (dropped.clone(), applied.clone());
    let mut app = TestApp::with(move || {
        let (d, a) = (d.clone(), a.clone());
        if visible.get() {
            {
                let flags = Flags(d, a);
                ui! { Slow(flags: flags) }
            }
        } else {
            ui! { Text("gone") }
        }
    });
    assert_eq!(nilk::task::in_flight(), 2);
    app.update(|| visible.set(false));
    app.settle();
    assert!(dropped.load(Ordering::SeqCst), "the future was not dropped");
    assert!(!applied.get(), "a cancelled task's result was applied");
    assert_eq!(nilk::task::in_flight(), 0);
}

/// Shared with the test: compared by pointer, as props must be `PartialEq`.
#[derive(Clone)]
struct Flags(Arc<AtomicBool>, std::rc::Rc<std::cell::Cell<bool>>);
impl PartialEq for Flags {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Slow(flags: Flags) -> Widget {
    let Flags(dropped, applied) = flags.clone();
    use_hook(move || {
        let flag = DropFlag(dropped);
        spawn_then(
            async move {
                let _flag = flag;
                sleep(Duration::from_secs(30)).await;
            },
            move |()| applied.set(true),
        );
    });
    let value = use_future(|| async {
        sleep(Duration::from_secs(30)).await;
        1
    });
    let pending = value.pending();
    ui! { Text("slow {pending}") }
}

#[test]
fn results_are_applied_on_the_ui_thread() {
    let ui_thread = std::thread::current().id();
    let ran_on = Arc::new(std::sync::Mutex::new(None));
    let r = ran_on.clone();
    let seen = Signal::new(None::<std::thread::ThreadId>);
    let mut app = TestApp::with(move || {
        let r = r.clone();
        use_hook(move || {
            spawn_then(
                async move {
                    *r.lock().unwrap() = Some(std::thread::current().id());
                },
                move |()| seen.set(Some(std::thread::current().id())),
            )
        });
        let done = seen.get().is_some();
        ui! { Text("done {done}") }
    });
    app.settle();
    assert!(app.tree().contains("done true"), "{}", app.tree());
    assert_eq!(seen.get(), Some(ui_thread));
    assert_ne!(*ran_on.lock().unwrap(), Some(ui_thread));
}

#[test]
fn use_future_restarts_and_reports_pending() {
    let runs = Arc::new(AtomicUsize::new(0));
    let r = runs.clone();
    let mut app = TestApp::with(move || {
        let r = r.clone();
        let f = use_future(move || {
            let n = r.fetch_add(1, Ordering::SeqCst);
            async move {
                sleep(Duration::from_millis(5)).await;
                n
            }
        });
        let v = f.value().map_or("none".to_string(), |v| v.to_string());
        let pending = f.pending();
        ui! {
            Column(children: [
                Text("value {v} pending {pending}"),
                Button(label: "restart", on_pressed: move |_| f.restart()),
            ])
        }
    });
    assert!(
        app.tree().contains("value none pending true"),
        "{}",
        app.tree()
    );
    app.settle();
    assert!(
        app.tree().contains("value 0 pending false"),
        "{}",
        app.tree()
    );
    app.press_button("restart");
    assert!(
        app.tree().contains("value 0 pending true"),
        "{}",
        app.tree()
    );
    app.settle();
    assert!(
        app.tree().contains("value 1 pending false"),
        "{}",
        app.tree()
    );
}

#[test]
fn spawn_from_a_handler_belongs_to_its_component() {
    let count = Signal::new(0);
    let mut app = TestApp::with(move || {
        ui! {
            Column(children: [
                Text("count {count}"),
                Button(label: "load", on_pressed: move |_| {
                    spawn_then(async { 5 }, move |n| count.update(|c| *c += n));
                }),
            ])
        }
    });
    app.press_button("load");
    app.press_button("load");
    app.settle();
    assert!(app.tree().contains("count 10"), "{}", app.tree());
}
