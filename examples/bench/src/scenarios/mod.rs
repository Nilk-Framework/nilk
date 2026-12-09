//! The scenarios. Each module has a model (its signals), `tick` (one step,
//! which the device timer and the host benchmarks call), and one view per
//! syntax: `builder`, `ui` and `rsx`.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use nilk::prelude::*;

pub mod chat;
pub mod counter;
pub mod list;
pub mod start;
pub mod ticker;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scenario {
    Start,
    Counter,
    Ticker,
    Chat,
    List,
    /// The list, while the runtime is busy: every 100 ms it computes for
    /// [`BUSY_MS`] (as an app doing heavy work would). With the runtime on
    /// the main thread, scrolling stutters; on its own thread it shouldn't.
    Busy,
}

/// How long each step of [`Scenario::Busy`] keeps the runtime busy.
pub const BUSY_MS: u64 = 50;

impl Scenario {
    pub const ALL: [Scenario; 6] = [
        Scenario::Start,
        Scenario::Counter,
        Scenario::Ticker,
        Scenario::Chat,
        Scenario::List,
        Scenario::Busy,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Scenario::Start => "start",
            Scenario::Counter => "counter",
            Scenario::Ticker => "ticker",
            Scenario::Chat => "chat",
            Scenario::List => "list",
            Scenario::Busy => "busy",
        }
    }

    pub fn parse(name: &str) -> Option<Scenario> {
        Scenario::ALL.into_iter().find(|s| s.name() == name)
    }

    /// How often the scenario's timer ticks, if it has one.
    pub fn period(self) -> Option<Duration> {
        match self {
            Scenario::Counter => Some(Duration::from_millis(1)),
            Scenario::Ticker => Some(Duration::from_millis(100)),
            Scenario::Chat => Some(Duration::from_millis(200)),
            Scenario::Busy => Some(Duration::from_millis(100)),
            Scenario::Start | Scenario::List => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Syntax {
    Builder,
    Ui,
    Rsx,
}

impl Syntax {
    pub const ALL: [Syntax; 3] = [Syntax::Builder, Syntax::Ui, Syntax::Rsx];

    pub fn name(self) -> &'static str {
        match self {
            Syntax::Builder => "builder",
            Syntax::Ui => "ui",
            Syntax::Rsx => "rsx",
        }
    }

    pub fn parse(name: &str) -> Option<Syntax> {
        Syntax::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// A scenario's state. Cloning shares it.
#[derive(Clone)]
pub struct Model {
    scenario: Scenario,
    state: State,
    ticks: Rc<Cell<u64>>,
}

#[derive(Clone)]
enum State {
    Start,
    Counter(counter::Model),
    Ticker(ticker::Model),
    Chat(chat::Model),
    List,
    Busy,
}

impl Model {
    pub fn new(scenario: Scenario) -> Model {
        let state = match scenario {
            Scenario::Start => State::Start,
            Scenario::Counter => State::Counter(counter::Model::new()),
            Scenario::Ticker => State::Ticker(ticker::Model::new()),
            Scenario::Chat => State::Chat(chat::Model::new()),
            Scenario::List => State::List,
            Scenario::Busy => State::Busy,
        };
        Model {
            scenario,
            state,
            ticks: Rc::new(Cell::new(0)),
        }
    }

    /// Ticks so far (for the report).
    pub fn ticks(&self) -> Rc<Cell<u64>> {
        self.ticks.clone()
    }

    /// One step: the counter counts, quotes move, a message arrives.
    pub fn tick(&self) {
        self.ticks.set(self.ticks.get() + 1);
        match &self.state {
            State::Counter(m) => m.tick(),
            State::Ticker(m) => m.tick(),
            State::Chat(m) => m.tick(),
            State::Busy => {
                let end = std::time::Instant::now() + Duration::from_millis(BUSY_MS);
                while std::time::Instant::now() < end {
                    std::hint::spin_loop();
                }
            }
            State::Start | State::List => {}
        }
    }

    /// Ticks on a timer for as long as the app runs.
    pub fn drive(&self) {
        let Some(period) = self.scenario.period() else {
            return;
        };
        let model = self.clone();
        spawn_each(
            move |tx| async move {
                // `interval` catches up after a late tick, so the rate
                // stays at one tick per period on average.
                let mut timer = tokio::time::interval(period);
                loop {
                    timer.tick().await;
                    tx.emit(());
                }
            },
            move |()| model.tick(),
        );
    }

    pub fn view(&self, syntax: Syntax) -> Widget {
        match (&self.state, syntax) {
            (State::Start, Syntax::Builder) => start::builder(),
            (State::Start, Syntax::Ui) => start::ui(),
            (State::Start, Syntax::Rsx) => start::rsx(),
            (State::Counter(m), Syntax::Builder) => counter::builder(m),
            (State::Counter(m), Syntax::Ui) => counter::ui(m),
            (State::Counter(m), Syntax::Rsx) => counter::rsx(m),
            (State::Ticker(m), Syntax::Builder) => ticker::builder(m),
            (State::Ticker(m), Syntax::Ui) => ticker::ui(m),
            (State::Ticker(m), Syntax::Rsx) => ticker::rsx(m),
            (State::Chat(m), Syntax::Builder) => chat::builder(m),
            (State::Chat(m), Syntax::Ui) => chat::ui(m),
            (State::Chat(m), Syntax::Rsx) => chat::rsx(m),
            (State::List | State::Busy, Syntax::Builder) => list::builder(),
            (State::List | State::Busy, Syntax::Ui) => list::ui(),
            (State::List | State::Busy, Syntax::Rsx) => list::rsx(),
        }
    }
}

/// A small deterministic random generator (the same numbers every run).
#[derive(Clone, Copy)]
pub struct Lcg(u64);

impl Lcg {
    pub fn new(seed: u64) -> Lcg {
        Lcg(seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407))
    }

    /// A number in `0..n`.
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

pub fn bold() -> TextStyle {
    TextStyle::new().font_weight(FontWeight::BOLD)
}

pub fn muted() -> TextStyle {
    TextStyle::new().font_size(13).color(Colors::GREY)
}
