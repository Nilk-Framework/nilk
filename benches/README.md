# Benchmarks

Nilk's performance work is measured here. Results go in `results/`: the
baseline in `baseline.md`, and one `after-stage-N.md` per stage of the
performance plan.

There are two kinds of measurement:

- **Host benchmarks** run the bench app's scenarios on the mock backend
  (`nilk-test`). They measure the core's own work: rendering, diffing, layout
  and the operations it emits. They don't need a device, and they are steady
  enough to show a change of a few percent.
- **Device benchmarks** run the bench app on a phone. They measure what users
  see: start-up time, frame times, dropped frames, CPU and memory.

## The bench app

`examples/bench` has six scenarios. Each is written three times, with
builders, `ui!` and `rsx!`, and a test (`tests/equivalence.rs`) checks that
all three emit the same native operations.

| Scenario | What it does |
|---|---|
| `start` | A static screen of about 200 widgets: time to first frame |
| `counter` | A counter written 1,000 times per second |
| `ticker` | 200 quotes, all changing every 100 ms |
| `chat` | A message appended every 200 ms to a list being scrolled |
| `list` | A 10,000-row list being scrolled |
| `busy` | The same list, scrolled while the app computes for 50 ms every 100 ms on the Nilk runtime's thread (device only) |

A link picks the scenario and syntax: `nilkbench://ticker/rsx`. Without one,
the app shows a menu.

While a scenario runs, the app logs one `NILK_BENCH {json}` line per second.
The line holds the counters from `nilk::stats` (flushes, renders, layouts,
measurements, native calls and bytes, views), plus memory and CPU time: of
the UI (main) thread, of the thread the Nilk runtime runs on (Stage 3: its
own), and of the process.
`examples/bench/src/report.rs` lists the fields.

## Counters

`nilk-core`'s `bench` feature turns on `nilk::stats`. Without that feature
the counters compile to nothing. A *native call* is one call from Rust into
the platform's UI code:

- **Android:** one JNI call into the Kotlin runtime: with command buffers
  (Stage 1), one per flush to apply the changes, plus the text and control
  measurements layout asks for;
- **iOS:** one backend operation;
- **mock backend:** one recorded op.

Bytes are the payload passed with those calls.

## Running

Host:

```sh
cargo bench -p nilk-benchmarks                             # time per step
cargo run -p nilk-benchmarks --release --bin counters      # work per step
```

Android, with the device awake and unlocked:

```sh
benches/run-android.py --out benches/results/android.md
benches/run-android.py --only ticker,chat --seconds 20     # a subset
```

On the host, `NILK_DIRECT_OPS=1` makes `nilk-test` call the mock backend
directly instead of through a command buffer, and `NILK_DETACHED=1` runs the
core as on its own thread: one detached buffer per call, with controls and
screens measured afterwards.

On Android the Nilk runtime runs on its own thread; `--main-thread-runtime`
launches the app with it on the main thread instead, to compare.

The script builds a release APK and installs it. Then for each scenario and
syntax it:

1. starts the app 10 times each cold, warm and hot (`am start -W`) and
   records the medians;
2. runs each update scenario for 10 seconds, swiping through the scrolling
   ones with `input swipe`;
3. reads frame times from `dumpsys gfxinfo` and the app's own
   `NILK_BENCH` lines.

iOS: no runner yet, because the iOS benchmarks need a Mac. The app builds
for iOS and logs the same `NILK_BENCH` lines (without memory, which comes
from `/proc` on Android); a simulator's frame times don't reflect a device.

## Comparing stages

- Compare only results from the same device, build type and settings, and
  record all three in the results file.
- **Host time** decides the 3% rule. Criterion reports a confidence interval;
  a change smaller than the interval is noise.
- **Host counters** are exact. Use them to show that a change does what it
  claims, e.g. fewer native calls per update.
- **Device numbers** vary by a few percent from run to run, which is why each
  is a median. Treat a device difference as real only when it's larger than
  the spread between runs.
