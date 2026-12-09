//! Builders, `ui!` and `rsx!` versions of each scenario emit the same
//! native operations: when they mount, after ticks, and while scrolling.

use nilk::NodeKind;
use nilk_bench::scenarios::Model;
use nilk_bench::{Route, Scenario, Syntax, parse_link};
use nilk_test::TestApp;

/// Every op a scenario emits: mount, three ticks, then (if it scrolls) two
/// scrolls with a tick in between.
fn script(scenario: Scenario, syntax: Syntax) -> Vec<String> {
    let model = Model::new(scenario);
    let view = model.clone();
    let mut app = TestApp::with(move || view.view(syntax));
    let mut ops = app.log();
    for _ in 0..3 {
        let m = model.clone();
        app.update(move || m.tick());
        ops.push("-- tick".into());
        ops.extend(app.log());
    }
    if !app.backend.all(NodeKind::ScrollView).is_empty() {
        let scroll = app.scroll_view(0);
        app.scroll(scroll, 900.0);
        ops.push("-- scroll".into());
        ops.extend(app.log());
        let m = model.clone();
        app.update(move || m.tick());
        app.scroll(scroll, 4000.0);
        ops.push("-- tick, scroll".into());
        ops.extend(app.log());
    }
    ops
}

#[test]
fn all_three_syntaxes_emit_the_same_ops() {
    for scenario in Scenario::ALL {
        let builder = script(scenario, Syntax::Builder);
        assert!(
            builder.len() > 10,
            "{scenario:?} emitted almost nothing: {builder:?}"
        );
        for syntax in [Syntax::Ui, Syntax::Rsx] {
            let other = script(scenario, syntax);
            if let Some(i) =
                (0..builder.len().max(other.len())).find(|&i| builder.get(i) != other.get(i))
            {
                panic!(
                    "{scenario:?}: {syntax:?} differs from builders at op {i}:\n  builder: {:?}\n  {syntax:?}: {:?}",
                    builder.get(i),
                    other.get(i)
                );
            }
        }
    }
}

#[test]
fn ticks_change_what_is_shown() {
    let model = Model::new(Scenario::Counter);
    let view = model.clone();
    let mut app = TestApp::with(move || view.view(Syntax::Rsx));
    app.log();
    let m = model.clone();
    app.update(move || {
        m.tick();
        m.tick();
    });
    assert!(app.log().iter().any(|op| op.contains("\"2\"")));
}

#[test]
fn links_pick_the_scenario_and_syntax() {
    assert_eq!(
        parse_link("nilkbench://ticker/rsx"),
        Some(Route::Run(Scenario::Ticker, Syntax::Rsx))
    );
    assert_eq!(
        parse_link("nilkbench://list"),
        Some(Route::Run(Scenario::List, Syntax::Ui))
    );
    assert_eq!(parse_link("nilkbench://nope/ui"), None);
    assert_eq!(parse_link("other://ticker/ui"), None);
}

#[test]
fn the_app_opens_a_scenario_from_a_link() {
    let mut app = TestApp::opened_with(nilk_bench::App::new(), "nilkbench://counter/builder");
    app.log();
    assert!(app.backend.tree().contains("1,000 writes per second"));
}
