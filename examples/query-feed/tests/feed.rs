//! The query feed on the mock backend: paging at the end of the list,
//! refresh, optimistic likes and writer queries.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use nilk::prelude::*;
use nilk_query::testing::TestClock;
use nilk_query::*;
use nilk_query_feed::{Api, Feed, PAGE, Server, TOTAL};
use nilk_test::TestApp;

fn app(server: &Arc<Server>) -> TestApp {
    let client = TestClock::new().client();
    let api = Api(server.clone());
    TestApp::with(move || {
        provide_query_client(client.clone());
        let api = api.clone();
        ui! { Feed(api: api) }
    })
}

fn has(app: &TestApp, text: &str) -> bool {
    app.tree().contains(text)
}

#[track_caller]
fn assert_shows(app: &TestApp, text: &str) {
    assert!(has(app, text), "expected {text:?} in\n{}", app.tree());
}

fn scroll_to_end(app: &mut TestApp) {
    let sv = app.scroll_view(0);
    let end = app.backend.max_scroll(sv);
    app.scroll(sv, end);
}

#[test]
fn pages_load_as_the_end_comes_near() {
    let server = Server::new(Duration::from_millis(1));
    let mut app = app(&server);
    app.settle();
    assert_shows(&app, &format!("{PAGE} posts"));
    assert_shows(&app, "Post #0:");
    for _ in 0..(TOTAL / PAGE) + 2 {
        scroll_to_end(&mut app);
        app.settle();
    }
    assert_shows(&app, &format!("{TOTAL} posts"));
    assert_shows(&app, &format!("That's all {TOTAL} posts"));
    assert_eq!(
        server.page_reads.load(Ordering::SeqCst),
        (TOTAL / PAGE) as usize
    );
}

#[test]
fn refresh_refetches_the_loaded_pages() {
    let server = Server::new(Duration::from_millis(1));
    let mut app = app(&server);
    app.settle();
    scroll_to_end(&mut app);
    app.settle();
    assert_shows(&app, &format!("{} posts", 2 * PAGE));
    let before = server.page_reads.load(Ordering::SeqCst);
    app.press_button("Refresh");
    app.settle();
    assert_eq!(server.page_reads.load(Ordering::SeqCst), before + 2);
    assert_shows(&app, &format!("{} posts", 2 * PAGE));
}

#[test]
fn a_like_shows_at_once_and_sticks() {
    // Slow enough to see the optimistic heart before the server answers.
    let server = Server::new(Duration::from_millis(200));
    let mut app = app(&server);
    app.settle();
    // Post 0 starts with 0 likes.
    app.press_button("♡ 0");
    app.flush();
    assert_shows(&app, "♥ 1");
    app.settle();
    assert_shows(&app, "♥ 1");
    // Refetched from the server, it's still liked.
    app.press_button("Refresh");
    app.settle();
    assert_shows(&app, "♥ 1");
}

#[test]
fn writers_are_fetched_once_each() {
    let server = Server::new(Duration::from_millis(1));
    let mut app = app(&server);
    app.settle();
    assert_shows(
        &app,
        "Writers: Ada (29), Grace (29), Linus (29), Margaret (29), Dennis (28)",
    );
    let after_first = server.author_reads.load(Ordering::SeqCst);
    assert_eq!(after_first, 7);
    scroll_to_end(&mut app);
    app.settle();
    // The next page has the same authors: none is fetched again.
    assert_eq!(server.author_reads.load(Ordering::SeqCst), after_first);
}
