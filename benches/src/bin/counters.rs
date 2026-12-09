//! Work per step of each scenario on the mock backend, from `nilk::stats`:
//! a Markdown table for `benches/results/`. Deterministic: the same code
//! gives the same numbers on any machine.

use nilk::stats;
use nilk_bench::Scenario;
use nilk_benchmarks::{Harness, cases};

const STEPS: u64 = 200;

fn main() {
    const { assert!(stats::ENABLED, "build with the `bench` feature of nilk") };
    println!(
        "| Scenario | Syntax | Live views | Mount: native calls | Per step: renders | layouts | \
         measures | native calls | native bytes | views created |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    for (scenario, syntax) in cases() {
        let before = stats::snapshot();
        let mut h = Harness::new(scenario, syntax);
        let mounted = stats::snapshot();
        let mount = mounted.since(&before);
        let live = mount.live_views();
        let per_step = if scenario == Scenario::Start {
            None
        } else {
            for _ in 0..STEPS {
                h.step();
            }
            Some(stats::snapshot().since(&mounted))
        };
        let cell = |f: fn(&stats::Snapshot) -> u64| match &per_step {
            Some(d) => format!("{:.1}", f(d) as f64 / STEPS as f64),
            None => "–".to_string(),
        };
        println!(
            "| {} | {} | {live} | {} | {} | {} | {} | {} | {} | {} |",
            scenario.name(),
            syntax.name(),
            mount.native_calls,
            cell(|d| d.renders),
            cell(|d| d.layouts),
            cell(|d| d.measures),
            cell(|d| d.native_calls),
            cell(|d| d.native_bytes),
            cell(|d| d.views_created),
        );
        drop(h);
    }
}
