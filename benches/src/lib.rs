//! Host benchmarks: the bench app's scenarios (`examples/bench`) on the mock
//! backend of `nilk-test`. They measure the core's own work (rendering,
//! diffing, layout, the ops it emits) without a device, so they are steady
//! enough to compare stages to within a few percent.
//!
//! - `cargo bench -p nilk-benchmarks`: time per step (criterion).
//! - `cargo run -p nilk-benchmarks --release --bin counters`: renders,
//!   layouts, native calls and bytes per step (deterministic).
//!
//! A step is one unit of each scenario's work: a tick of the counter or the
//! ticker, a chat message plus a 200 dp scroll, 320 dp of scrolling in the
//! 10,000-row list. `start` has no steps: mounting it is what's measured.

use nilk::NodeId;
use nilk_bench::scenarios::Model;
use nilk_bench::{Scenario, Syntax};
use nilk_test::TestApp;

/// One scenario mounted on the mock backend.
pub struct Harness {
    pub app: TestApp,
    model: Model,
    scenario: Scenario,
    scroll: Option<NodeId>,
    offset: f32,
    down: bool,
}

impl Harness {
    /// Mounts `scenario` written in `syntax`.
    pub fn new(scenario: Scenario, syntax: Syntax) -> Harness {
        let model = Model::new(scenario);
        let view = model.clone();
        let mut app = TestApp::with(move || view.view(syntax));
        let scroll =
            (!app.backend.all(nilk::NodeKind::ScrollView).is_empty()).then(|| app.scroll_view(0));
        app.backend.take_ops();
        Harness {
            app,
            model,
            scenario,
            scroll,
            offset: 0.0,
            down: true,
        }
    }

    /// One step of work (see the crate docs).
    pub fn step(&mut self) {
        match self.scenario {
            Scenario::Start => {}
            Scenario::Counter | Scenario::Ticker => self.tick(),
            Scenario::Chat => {
                self.tick();
                self.scroll_by(200.0);
            }
            Scenario::List | Scenario::Busy => self.scroll_by(320.0),
        }
        self.app.backend.take_ops();
    }

    fn tick(&mut self) {
        let model = self.model.clone();
        self.app.update(move || model.tick());
    }

    /// Scrolls down by `delta`, and back up once at the end (ping-pong).
    fn scroll_by(&mut self, delta: f32) {
        let Some(node) = self.scroll else {
            return;
        };
        let max = self.app.backend.max_scroll(node);
        if self.down && self.offset + delta > max {
            self.down = false;
        } else if !self.down && self.offset - delta < 0.0 {
            self.down = true;
        }
        self.offset = if self.down {
            self.offset + delta
        } else {
            self.offset - delta
        }
        .clamp(0.0, max);
        self.app.scroll(node, self.offset);
    }
}

/// Every scenario in every syntax, but `busy` (the list while the runtime
/// burns CPU, which only means something on a device).
pub fn cases() -> impl Iterator<Item = (Scenario, Syntax)> {
    Scenario::ALL
        .into_iter()
        .filter(|s| *s != Scenario::Busy)
        .flat_map(|s| Syntax::ALL.into_iter().map(move |x| (s, x)))
}
