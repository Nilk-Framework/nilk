//! Time per step of each scenario on the mock backend (see the crate docs).

use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use nilk_bench::Scenario;
use nilk_benchmarks::{Harness, cases};

fn scenarios(c: &mut Criterion) {
    for (scenario, syntax) in cases() {
        let name = format!("{}/{}", scenario.name(), syntax.name());
        if scenario == Scenario::Start {
            // Mount, first layout included. Only one app may exist at a
            // time, so each is dropped (untimed) before the next.
            c.bench_function(&format!("{name}/mount"), |b| {
                b.iter_custom(|iters| {
                    let mut total = Duration::ZERO;
                    for _ in 0..iters {
                        let started = Instant::now();
                        let h = Harness::new(scenario, syntax);
                        total += started.elapsed();
                        drop(h);
                    }
                    total
                })
            });
        } else {
            let mut h = Harness::new(scenario, syntax);
            c.bench_function(&format!("{name}/step"), |b| b.iter(|| h.step()));
        }
    }
}

criterion_group!(benches, scenarios);
criterion_main!(benches);
