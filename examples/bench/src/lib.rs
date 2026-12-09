//! Benchmark app. Each scenario is written three times, once per syntax
//! (builders, `ui!`, `rsx!`), and the three emit the same native
//! operations (`tests/equivalence.rs`).
//!
//! A link picks what runs: `nilkbench://<scenario>/<syntax>`, e.g.
//! `nilkbench://ticker/rsx`. Without one the app shows a menu. While a
//! scenario runs, the app logs one `NILK_BENCH` line per second with the
//! counters from `nilk::stats` (see [`report`]); `benches/run-android.sh`
//! collects them.
//!
//! | Scenario | What it does |
//! |---|---|
//! | `start` | A static screen of about 200 widgets: time to first frame |
//! | `counter` | A counter written 1,000 times per second |
//! | `ticker` | 200 quotes, all of them changing every 100 ms |
//! | `chat` | A message appended every 200 ms to a list you scroll |
//! | `list` | A 10,000-row list to scroll |

use nilk::prelude::*;

pub mod report;
pub mod scenarios;

pub use scenarios::{Scenario, Syntax};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Route {
    Menu,
    Run(Scenario, Syntax),
}

/// `nilkbench://ticker/rsx` → `Run(Ticker, Rsx)`.
pub fn parse_link(url: &str) -> Option<Route> {
    let rest = url.strip_prefix("nilkbench://")?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let scenario = Scenario::parse(parts.next()?)?;
    let syntax = Syntax::parse(parts.next().unwrap_or("ui"))?;
    Some(Route::Run(scenario, syntax))
}

#[component]
pub fn App() -> Widget {
    Navigator::new()
        .initial(Route::Menu)
        .deep_link(|url| parse_link(url).map(|r| vec![r]))
        .builder(|route: &Route| -> Widget {
            match *route {
                Route::Menu => Menu::new().into(),
                Route::Run(scenario, syntax) => {
                    Runner::new().scenario(scenario).syntax(syntax).into()
                }
            }
        })
        .into()
}

/// Every scenario in every syntax, for running by hand.
#[component]
pub fn Menu() -> Widget {
    let nav = use_navigator::<Route>();
    let mut rows: Vec<Widget> = vec![
        Text::new("Nilk bench")
            .style(TextStyle::new().font_size(22).font_weight(FontWeight::BOLD))
            .into(),
    ];
    for scenario in Scenario::ALL {
        let buttons: Vec<Widget> = Syntax::ALL
            .into_iter()
            .map(|syntax| {
                Button::new()
                    .label(syntax.name())
                    .on_pressed(move |_| nav.push(Route::Run(scenario, syntax)))
                    .into()
            })
            .collect();
        rows.push(
            Row::new()
                .spacing(8)
                .children(widgets![
                    SizedBox::new().width(90).child(Text::new(scenario.name())),
                    buttons,
                ])
                .into(),
        );
    }
    SafeArea::new()
        .child(
            Padding::new()
                .padding(EdgeInsets::all(16))
                .child(Column::new().spacing(12).children(rows)),
        )
        .into()
}

/// Runs one scenario: its model, the timer that drives it, and the
/// once-a-second report.
#[component]
pub fn Runner(scenario: Scenario, syntax: Syntax) -> Widget {
    let model = use_hook(|| scenarios::Model::new(scenario));
    use_hook({
        let model = model.clone();
        move || {
            report::start(scenario, syntax, model.ticks());
            model.drive();
        }
    });
    SafeArea::new().child(model.view(syntax)).into()
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
