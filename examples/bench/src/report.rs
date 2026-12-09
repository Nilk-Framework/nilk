//! Once a second, one log line with what the last second cost:
//!
//! ```text
//! NILK_BENCH {"scenario":"ticker","syntax":"rsx","second":3,"ticks":10,...}
//! ```
//!
//! Fields: `ticks` (scenario steps applied), `flushes`, `flush_us`,
//! `renders`, `layouts`, `layout_us`, `measures`, `native_calls`,
//! `native_bytes`, `events`, `views_created`, `views_destroyed`, `live_views`
//! (since start), and on Android/Linux `rss_kb` and `hwm_kb` (resident
//! memory now and at its peak) and `ui_cpu_ms`, `rt_cpu_ms` and `cpu_ms`
//! (CPU time of the main (UI) thread, of the thread running the Nilk
//! runtime, and of the whole process in the last second, at the kernel's
//! 10 ms resolution; with the runtime on the main thread, the first two are
//! the same thread). See `nilk::stats` for what the others count.

use std::cell::Cell;
use std::fmt::Write;
use std::rc::Rc;
use std::time::Duration;

use nilk::prelude::*;
use nilk::stats::{self, Snapshot};

use crate::{Scenario, Syntax};

/// Starts the reports. Call once, when the scenario mounts.
pub fn start(scenario: Scenario, syntax: Syntax, ticks: Rc<Cell<u64>>) {
    nilk::log::info!(
        "NILK_BENCH_START {{\"scenario\":\"{}\",\"syntax\":\"{}\",\"counters\":{}}}",
        scenario.name(),
        syntax.name(),
        stats::ENABLED
    );
    let mut last = stats::snapshot();
    let mut last_ticks = ticks.get();
    let mut last_cpu = cpu_ms();
    let mut second = 0u64;
    spawn_each(
        |tx| async move {
            let mut timer = tokio::time::interval(Duration::from_secs(1));
            timer.tick().await;
            loop {
                timer.tick().await;
                tx.emit(());
            }
        },
        move |()| {
            second += 1;
            let now = stats::snapshot();
            let cpu = cpu_ms();
            let mut line = line(
                scenario,
                syntax,
                second,
                ticks.get() - last_ticks,
                &now,
                &last,
            );
            if let (Some((ui, rt, all)), Some((ui0, rt0, all0))) = (cpu, last_cpu) {
                line.pop();
                let _ = write!(
                    line,
                    ",\"ui_cpu_ms\":{},\"rt_cpu_ms\":{},\"cpu_ms\":{}}}",
                    ui - ui0,
                    rt - rt0,
                    all - all0
                );
            }
            nilk::log::info!("NILK_BENCH {line}");
            last = now;
            last_ticks = ticks.get();
            last_cpu = cpu;
        },
    );
}

/// One report as JSON.
pub fn line(
    scenario: Scenario,
    syntax: Syntax,
    second: u64,
    ticks: u64,
    now: &Snapshot,
    last: &Snapshot,
) -> String {
    let d = now.since(last);
    let mut s = format!(
        "{{\"scenario\":\"{}\",\"syntax\":\"{}\",\"second\":{second},\"ticks\":{ticks},\
         \"flushes\":{},\"flush_us\":{},\"renders\":{},\"layouts\":{},\"layout_us\":{},\
         \"measures\":{},\"native_calls\":{},\"native_bytes\":{},\"events\":{},\
         \"views_created\":{},\"views_destroyed\":{},\"live_views\":{}",
        scenario.name(),
        syntax.name(),
        d.flushes,
        d.flush_ns / 1000,
        d.renders,
        d.layouts,
        d.layout_ns / 1000,
        d.measures,
        d.native_calls,
        d.native_bytes,
        d.events,
        d.views_created,
        d.views_destroyed,
        now.live_views(),
    );
    if let Some((rss, hwm)) = memory_kb() {
        let _ = write!(s, ",\"rss_kb\":{rss},\"hwm_kb\":{hwm}");
    }
    s.push('}');
    s
}

/// Resident memory now and at its peak, from `/proc/self/status`.
fn memory_kb() -> Option<(u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| -> Option<u64> {
        let line = status.lines().find(|l| l.starts_with(name))?;
        line[name.len()..]
            .trim()
            .trim_end_matches("kB")
            .trim()
            .parse()
            .ok()
    };
    Some((field("VmRSS:")?, field("VmHWM:")?))
}

/// CPU time used so far by the main thread (its id is the process's), by
/// this thread (the runtime's: reports run there) and by the whole process,
/// in milliseconds, from `/proc`.
fn cpu_ms() -> Option<(u64, u64, u64)> {
    Some((
        stat_ms(&format!("/proc/self/task/{}/stat", std::process::id()))?,
        stat_ms("/proc/thread-self/stat")?,
        stat_ms("/proc/self/stat")?,
    ))
}

/// `utime + stime` of a `/proc/.../stat` file, in milliseconds (Linux and
/// Android count in 10 ms ticks).
fn stat_ms(path: &str) -> Option<u64> {
    let stat = std::fs::read_to_string(path).ok()?;
    // Fields after the command name, which is in parentheses and may hold
    // spaces: state is field 3, utime 14 and stime 15.
    let rest = &stat[stat.rfind(')')? + 2..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some((utime + stime) * 10)
}
