# Baseline (Stage 0)

What Nilk costs before any of the performance stages. Each later stage
compares against these numbers in `after-stage-N.md`. `benches/README.md`
explains how to reproduce them.

All three syntaxes emit exactly the same native operations
(`examples/bench/tests/equivalence.rs`), so on the device any difference
between their rows is run-to-run noise.

## Host (mock backend)

Intel Core i5-6300U, Linux, rustc 1.100.1, `cargo bench` (release).

### Time per step (criterion: estimate, 95% interval)

A step is: one tick of the counter or the ticker; a chat message plus a
200 dp scroll; 320 dp of scrolling in the list. `start` is timed while it
mounts.

| Benchmark | Time | Interval |
|---|---:|---:|
| start/builder/mount | 1.0734 ms | 1.0583 ms – 1.0910 ms |
| start/ui/mount | 1.0865 ms | 1.0673 ms – 1.1100 ms |
| start/rsx/mount | 1.0719 ms | 1.0619 ms – 1.0829 ms |
| counter/builder/step | 10.576 µs | 10.477 µs – 10.690 µs |
| counter/ui/step | 10.790 µs | 10.565 µs – 11.057 µs |
| counter/rsx/step | 10.699 µs | 10.567 µs – 10.850 µs |
| ticker/builder/step | 4.7011 ms | 4.6411 ms – 4.7698 ms |
| ticker/ui/step | 4.5564 ms | 4.5167 ms – 4.6030 ms |
| ticker/rsx/step | 4.5905 ms | 4.5476 ms – 4.6407 ms |
| chat/builder/step | 1.0204 ms | 1.0095 ms – 1.0318 ms |
| chat/ui/step | 1.0155 ms | 1.0054 ms – 1.0262 ms |
| chat/rsx/step | 997.84 µs | 990.76 µs – 1.0050 ms |
| list/builder/step | 238.53 µs | 235.83 µs – 241.75 µs |
| list/ui/step | 239.13 µs | 236.40 µs – 242.08 µs |
| list/rsx/step | 238.82 µs | 236.08 µs – 242.14 µs |

### Work per step (`--bin counters`, exact)

| Scenario | Syntax | Live views | Mount: native calls | Per step: renders | layouts | measures | native calls | native bytes | views created |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| start | builder | 83 | 318 | – | – | – | – | – | – |
| start | ui | 83 | 318 | – | – | – | – | – | – |
| start | rsx | 83 | 318 | – | – | – | – | – | – |
| counter | builder | 3 | 11 | 1.0 | 1.0 | 1.0 | 3.0 | 21.2 | 0.0 |
| counter | ui | 3 | 11 | 1.0 | 1.0 | 1.0 | 3.0 | 21.2 | 0.0 |
| counter | rsx | 3 | 11 | 1.0 | 1.0 | 1.0 | 3.0 | 21.2 | 0.0 |
| ticker | builder | 602 | 2208 | 1.0 | 1.0 | 195.2 | 592.5 | 8043.6 | 0.0 |
| ticker | ui | 602 | 2208 | 1.0 | 1.0 | 195.2 | 592.5 | 8043.6 | 0.0 |
| ticker | rsx | 602 | 2208 | 1.0 | 1.0 | 195.2 | 592.5 | 8043.6 | 0.0 |
| chat | builder | 32 | 132 | 3.3 | 2.3 | 1.1 | 34.7 | 908.6 | 6.5 |
| chat | ui | 32 | 132 | 3.3 | 2.3 | 1.1 | 34.7 | 908.6 | 6.5 |
| chat | rsx | 32 | 132 | 3.3 | 2.3 | 1.1 | 34.7 | 908.6 | 6.5 |
| list | builder | 44 | 162 | 1.0 | 1.0 | 10.0 | 37.1 | 1268.4 | 0.1 |
| list | ui | 44 | 162 | 1.0 | 1.0 | 10.0 | 37.1 | 1268.4 | 0.1 |
| list | rsx | 44 | 162 | 1.0 | 1.0 | 10.0 | 37.1 | 1268.4 | 0.1 |

## Android device

Device: Redmi 13C (23106RN0DA, MT6769V/CZ), Android 14, arm64-v8a. Display 90 Hz, portrait. Branch perf-stage-0 (main at bca9248 plus this stage's instrumentation), release build, 2026-12-09.

#### Cold start (am start -W TotalTime, ms)

| Syntax | Median | Min | Max | Runs |
|---|---:|---:|---:|---:|
| builder | 774 | 747 | 1,135 | 10 |
| ui | 858 | 776 | 1,043 | 10 |
| rsx | 858 | 781 | 2,007 | 10 |

#### Frames (dumpsys gfxinfo, median of 3 runs of 10 s)

| Scenario | Syntax | Frames | Janky | p50 ms | p90 ms | p95 ms | p99 ms |
|---|---|---:|---:|---:|---:|---:|---:|
| counter | builder | 431 | 160 (37.1%) | 16 | 34 | 38 | 48 |
| counter | ui | 459 | 119 (25.9%) | 21 | 31 | 38 | 53 |
| counter | rsx | 356 | 188 (52.8%) | 20 | 40 | 46 | 57 |
| ticker | builder | 11 | 11 (100.0%) | 1,000 | 1,250 | 1,350 | 1,350 |
| ticker | ui | 12 | 12 (100.0%) | 950 | 1,050 | 1,500 | 1,500 |
| ticker | rsx | 11 | 11 (100.0%) | 1,000 | 1,250 | 1,500 | 1,500 |
| chat | builder | 600 | 5 (0.8%) | 22 | 28 | 31 | 34 |
| chat | ui | 605 | 4 (0.7%) | 23 | 26 | 30 | 32 |
| chat | rsx | 607 | 5 (0.8%) | 23 | 26 | 30 | 34 |
| list | builder | 602 | 6 (1.0%) | 22 | 27 | 31 | 34 |
| list | ui | 599 | 4 (0.7%) | 22 | 27 | 30 | 36 |
| list | rsx | 603 | 4 (0.7%) | 23 | 25 | 27 | 32 |

#### Work per second (median of every second after warm-up, 3 runs)

| Scenario | Syntax | Ticks | Flushes | Flush ms | Layout ms | Renders | Native calls | Native KB | Calls per flush | UI CPU ms | Process CPU ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| counter | builder | 1,000 | 624 | 914.7 | 788.2 | 1,248 | 2,430 | 185.7 | 3.9 | 980 | 1,200 |
| counter | ui | 1,000 | 588 | 901.6 | 774.4 | 1,167 | 2,282 | 173.9 | 3.9 | 970 | 1,200 |
| counter | rsx | 1,000 | 606 | 916.3 | 788.5 | 1,213 | 2,371 | 180.8 | 3.9 | 980 | 1,180 |
| ticker | builder | 10 | 4 | 951.4 | 606.2 | 9 | 3,843 | 321.4 | 854.0 | 970 | 1,005 |
| ticker | ui | 10 | 5 | 953.1 | 632.8 | 10 | 4,359 | 365.2 | 871.8 | 980 | 990 |
| ticker | rsx | 10 | 5 | 963.0 | 632.1 | 10 | 4,015 | 334.3 | 803.0 | 980 | 1,030 |
| chat | builder | 5 | 13 | 80.3 | 12.0 | 25 | 310 | 14.6 | 23.8 | 195 | 490 |
| chat | ui | 5 | 13 | 65.7 | 11.7 | 26 | 294 | 12.6 | 22.7 | 180 | 475 |
| chat | rsx | 5 | 13 | 70.4 | 11.3 | 26 | 330 | 13.9 | 25.4 | 190 | 485 |
| list | builder | 0 | 16 | 60.6 | 9.6 | 14 | 384 | 21.9 | 24.8 | 200 | 500 |
| list | ui | 0 | 15 | 62.6 | 10.5 | 14 | 393 | 22.3 | 26.2 | 200 | 500 |
| list | rsx | 0 | 15 | 61.2 | 9.4 | 14 | 370 | 21.3 | 24.6 | 195 | 490 |

#### Memory (from /proc/self/status)

| Scenario | Syntax | Steady RSS MB | Peak RSS MB | Live views |
|---|---|---:|---:|---:|
| counter | builder | 157.7 | 204.9 | 5 |
| counter | ui | 158.0 | 199.3 | 5 |
| counter | rsx | 159.9 | 205.4 | 5 |
| ticker | builder | 175.6 | 229.1 | 604 |
| ticker | ui | 176.8 | 229.5 | 604 |
| ticker | rsx | 181.2 | 229.6 | 604 |
| chat | builder | 166.9 | 174.0 | 56 |
| chat | ui | 164.3 | 174.1 | 54 |
| chat | rsx | 166.0 | 173.3 | 48 |
| list | builder | 162.0 | 168.7 | 64 |
| list | ui | 162.0 | 168.9 | 67 |
| list | rsx | 162.4 | 168.8 | 67 |

#### Size

APK 2,536 KB; libnilk_bench.so 1,861 KB (1,861 KB compressed in the APK).

## iOS

Not measured yet: this needs a Mac (simulator or device), and none was
available. The bench app builds for iOS and logs the same counters.

## What the baseline shows

- **Ticker: the UI thread is saturated.**
  - One update of 200 rows takes about 190 ms on the phone (4.6 ms on the
    host): renders, the diff, 195 text measurements and about 850 native
    calls.
  - The UI thread is busy about 97% of the time, and the screen draws only
    about one frame per second.
  - The flushes are posted to the main looper (`Handler.post`) rather than
    tied to vsync, so they leave almost no room for drawing.
- **Counter: each small update costs about 1.5 ms**, and most of that is
  layout (788 of 915 ms per second). A new number is a new string, so its
  text measurement misses the cache and crosses JNI every time.
  - 600 flushes per second take 98% of the UI thread.
  - 26–53% of frames are janky.
- **Scrolling (chat, list) is not smooth.**
  - Frames take about 22 ms at the median, against an 11.1 ms budget at
    90 Hz, while gfxinfo marks only about 1% as janky.
  - The UI thread spends about 200 ms per second in flushes that place
    recycled rows: about 25 native calls per flush and 15 per second.
- **Native calls per flush:**
  - about 4 for one changed label;
  - about 25 when the list scrolls;
  - about 850 when 200 rows change.

  Each is its own JNI call, and each looks up its class and method by name.
- **Start-up:** about 0.8 s from launch to first frame for a 200-widget
  screen (83 native views). The spread is wide: the maximum is 2.0 s.
- **Memory:** about 160 MB resident while steady and 230 MB at peak (the
  ticker). That covers the whole process, the Android runtime included.

These match the audit's predictions. Stage 1 (batching) should mainly cut
the ticker's and scrolling's native calls. Stage 3 (moving work off the main
thread) addresses saturation. Stage 4 (fine-grained updates) attacks the
per-update renders, diffs and re-measurements.
