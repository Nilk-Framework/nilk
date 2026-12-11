//! The feed demo on the mock backend: virtualization, recycling, likes,
//! paging to 1,000 posts, and both syntaxes.

use nilk::{Event, NodeKind, Size, Widget};
use nilk_feed::{PAGE, TOTAL, builders, post, ui_syntax};
use nilk_test::TestApp;

fn post_ids(app: &TestApp) -> Vec<usize> {
    app.backend
        .all(NodeKind::Text)
        .into_iter()
        .filter_map(|id| app.backend.text(id).strip_prefix('#')?.parse().ok())
        .collect()
}

/// The like button (a `GestureDetector`) of the first post on screen.
fn like_button(app: &TestApp) -> nilk::NodeId {
    let heart = app
        .backend
        .find(|k, t, _| k == NodeKind::Text && (t.starts_with('♡') || t.starts_with('♥')))
        .expect("a like button");
    app.backend.parent(heart).unwrap()
}

fn scroll_by(app: &mut TestApp, delta: f32) {
    let sv = app.scroll_view(0);
    let at = app.backend.scroll_offset(sv);
    app.scroll(sv, at + delta);
}

/// Scrolls, likes, loads images; returns every op and the final tree.
fn script(root: Widget) -> (Vec<String>, String) {
    let mut app = TestApp::new(root);
    let mut log = app.log();
    let first_image = app.nth(NodeKind::Image, 0);
    app.send(first_image, Event::ImageLoaded(Size::new(600, 400)));
    let like = like_button(&app);
    app.tap(like, 1.0, 1.0);
    for _ in 0..20 {
        scroll_by(&mut app, 450.0);
    }
    log.extend(app.log());
    (log, app.tree())
}

#[test]
fn ui_and_builder_versions_emit_identical_ops() {
    let (a, tree_a) = script(ui_syntax::App::new().into());
    let (b, tree_b) = script(builders::App::new().into());
    assert_eq!(a.len(), b.len());
    assert_eq!(a, b);
    assert_eq!(tree_a, tree_b);
}

#[test]
fn only_rows_near_the_screen_exist() {
    let app = TestApp::new(ui_syntax::App::new());
    let ids = post_ids(&app);
    assert_eq!(ids[0], 0);
    assert!(ids.len() < 12, "{ids:?}");
    assert!(
        app.backend.node_count() < 150,
        "{}",
        app.backend.node_count()
    );
}

#[test]
fn memory_stays_flat_through_all_1000_posts() {
    let mut app = TestApp::new(ui_syntax::App::new());
    let sv = app.scroll_view(0);
    let mut most = 0;
    let mut steps = 0;
    // Scroll a screen at a time to the very end, loading pages on the way.
    while !app
        .backend
        .find(|_, t, _| t == "That's all 1000 posts")
        .is_some()
    {
        scroll_by(&mut app, 600.0);
        most = most.max(app.backend.node_count());
        steps += 1;
        assert!(steps < 2000, "never reached the end");
    }
    let ids = post_ids(&app);
    assert_eq!(*ids.last().unwrap(), TOTAL - 1);
    // A screenful of rows at any point: the count never grows with the
    // posts scrolled past.
    assert!(most < 200, "{most} native views at most");
    // And back to the top.
    app.scroll(sv, 0.0);
    assert_eq!(post_ids(&app)[0], 0);
    assert!(app.backend.node_count() <= most);
}

#[test]
fn pages_load_at_the_end() {
    let mut app = TestApp::new(ui_syntax::App::new());
    app.text_node(&format!("{PAGE} posts · 0"));
    let loaded = |app: &TestApp, posts: usize| {
        app.backend
            .find(|_, t, _| t.starts_with(&format!("{posts} posts")))
            .is_some()
    };
    // A screen down is far from the end: no new page.
    scroll_by(&mut app, 600.0);
    assert!(loaded(&app, PAGE), "{}", app.tree());
    // Jump to the end. Where that lands depends on the estimated extent of
    // the posts not measured yet, so don't wait for a given post: wait for
    // the next page, and give up after a few jumps rather than hang.
    let sv = app.scroll_view(0);
    for _ in 0..5 {
        if loaded(&app, 2 * PAGE) {
            break;
        }
        app.scroll(sv, app.backend.max_scroll(sv));
    }
    assert!(loaded(&app, 2 * PAGE), "{}", app.tree());
}

#[test]
fn likes_belong_to_posts_not_rows() {
    let mut app = TestApp::new(ui_syntax::App::new());
    let likes = post(0).likes;
    let like = like_button(&app);
    app.tap(like, 1.0, 1.0);
    app.text_node(&format!("♥ {}", likes + 1));
    // Scroll far enough that post 0's row is reused, then come back.
    for _ in 0..10 {
        scroll_by(&mut app, 600.0);
    }
    assert!(!post_ids(&app).contains(&0));
    assert_eq!(
        app.backend
            .find(|_, t, _| t.starts_with('♥'))
            .map(|n| app.backend.text(n).to_string()),
        None,
        "no other post is liked"
    );
    app.scroll(app.scroll_view(0), 0.0);
    app.text_node(&format!("♥ {}", likes + 1));
}

#[test]
fn posts_are_deterministic() {
    assert_eq!(post(7), post(7));
    assert_ne!(post(7).body, post(8).body);
    assert!(post(3).image.is_some() && post(4).image.is_none());
}
