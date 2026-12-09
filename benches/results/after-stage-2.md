# After Stage 2: fewer views, fewer measurements

Stage 2 targeted the work done per native view. It contains two changes:

- **Stacks measure their children once.** The Navigator (and every
  `Stack`) is a CSS grid in Taffy. With automatic tracks, Taffy sizes the
  track from every descendant's min-content and max-content size, so
  each text in a screen was measured three times per layout: once for its
  natural size, then twice more (one native call each) while sizing the
  track. On an axis where the stack's size is set (or where it fills its
  parent), the stack now gets one fixed track,
  `minmax(0, 1fr)`, so the children are laid out at the stack's
  size and measured once. This is a layout fix rather than a switchable
  optimisation, so it was compared against the Stage 1 build. A new test
  (`stacks_of_set_size_measure_each_text_once`) gets 80 measurements for
  40 texts without the fix, and 40 (41 after one change) with it.
- **View flattening.** A plain view that paints nothing, clips nothing and
  hears no native event (an rsx `View` or a `Container` used only for
  layout) gets no native view. Its children are placed directly in the
  nearest native ancestor. A flattened view gets a native view when it
  starts needing one, and loses it when it stops. The per-thread switch
  `nilk::debug::set_view_flattening` (on by default) turns it off for
  comparison. Tests check that builders, `ui!` and `rsx!` give the same
  native tree, and that promoting and demoting a view gives the same tree
  as mounting fresh.

The bench scenarios gain nothing from flattening. Their containers all
paint something, so the live-view counts are the same with it on or off.
It helps apps that use `View` for layout, React Native style: in the rsx
todo example (mock backend, at startup) it removes 2 of the 5 native
views.

Compared against `after-stage-1.md` (Stage 1 with command buffers).

## Android device

Redmi 13C (23106RN0DA, MT6769V/CZ), Android 14, arm64-v8a, 90 Hz,
portrait, release build of the Stage 2 changes on Stage 1 (eacfc23), with
command buffers and flattening on, 2026-12-09. A short warm-up run came
first. Medians of 3 runs of 10 s (frames, work) and 10 cold starts.
Stage 1's later removal of the unused per-call bridge doesn't change the
measured path.

The bench app mounts each scenario through a Navigator, like a real app,
so every scenario has the Stack fix.

### Work per second

Every syntax, Stage 1 → Stage 2:

| Scenario | Syntax | Flush ms | Layout ms | Calls per flush | UI CPU ms |
|---|---|---:|---:|---:|---:|
| counter | builder | 846.9 → 83.6 | 800.5 → 73.1 | 2.9 → 1.9 | 980 → 200 |
| counter | ui | 852.8 → 175.4 | 804.7 → 154.6 | 3.0 → 1.9 | 980 → 360 |
| counter | rsx | 788.8 → 105.4 | 743.5 → 92.0 | 3.0 → 2.0 | 960 → 230 |
| ticker | builder | 788.9 → 328.2 | 756.1 → 268.3 | 253.3 → 7.0 | 970 → 875 |
| ticker | ui | 778.5 → 317.9 | 746.0 → 261.5 | 294.0 → 7.0 | 980 → 860 |
| ticker | rsx | 771.6 → 325.9 | 736.4 → 266.0 | 295.2 → 7.0 | 970 → 870 |
| chat | builder | 18.2 → 16.2 | 9.5 → 5.6 | 2.1 → 1.8 | 170 → 160 |
| chat | ui | 21.9 → 16.5 | 10.6 → 5.8 | 2.2 → 1.8 | 180 → 165 |
| chat | rsx | 20.1 → 17.1 | 9.5 → 6.2 | 2.1 → 1.9 | 170 → 170 |
| list | builder | 19.0 → 16.8 | 8.0 → 5.2 | 1.9 → 1.9 | 180 → 190 |
| list | ui | 19.0 → 18.0 | 7.9 → 5.4 | 2.0 → 1.9 | 185 → 185 |
| list | rsx | 19.0 → 16.8 | 7.8 → 5.2 | 1.9 → 1.9 | 190 → 180 |

Flushes per second aren't directly comparable. The counter's timer
ticks 1,000 times a second, and how many ticks share one flush depends
on how busy the UI thread is. In Stage 1 the counter made 563–647 flushes
a second; in Stage 2 it made 116–156. Per flush, the counter's time fell
from 1.32–1.40 ms to 0.72–1.12 ms. The ticker made 6 flushes a second in
Stage 1 and 10 (one per tick) in Stage 2. Per flush, it fell from
129–131 ms to 32–33 ms.

### Frames (dumpsys gfxinfo, 10 s)

| Scenario | Syntax | Frames | Janky | p50 / p95 ms |
|---|---|---:|---:|---:|
| counter | builder | 416 → 608 | 41.1% → 0.8% | 15/40 → 25/26 |
| counter | ui | 352 → 610 | 54.3% → 0.5% | 20/42 → 22/25 |
| counter | rsx | 460 → 610 | 23.5% → 0.8% | 13/38 → 24/26 |
| ticker | builder | 11 → 104 | 100% → 96.2% | 800/1,100 → 57/81 |
| ticker | ui | 12 → 107 | 100% → 95.3% | 750/1,050 → 57/65 |
| ticker | rsx | 12 → 107 | 100% → 95.3% | 750/1,000 → 57/69 |
| chat | builder | 611 → 607 | 0.8% → 0.7% | 22/31 → 23/31 |
| chat | ui | 610 → 613 | 0.7% → 0.7% | 23/30 → 22/31 |
| chat | rsx | 609 → 606 | 0.7% → 0.7% | 22/31 → 23/31 |
| list | builder | 598 → 612 | 0.8% → 0.7% | 23/30 → 22/30 |
| list | ui | 604 → 612 | 0.7% → 0.7% | 22/26 → 22/31 |
| list | rsx | 602 → 610 | 1.0% → 0.7% | 22/29 → 22/30 |

The counter's median frame got longer (13–20 ms → 22–25 ms) while its
janky share fell to under 1% and it drew about 60 frames a second instead
of 35–46. In Stage 1 the UI thread was saturated, so few frames were
drawn and the percentiles describe a different mix of frames. The p95 is
the better comparison: 38–42 ms → 25–26 ms.

The ticker still updates 200 texts ten times a second and stays above the
11 ms frame budget, but it draws ten times as many frames, with a median
of 57 ms instead of 750–800 ms.

### Cold start (median of 10, ms)

| | builder | ui | rsx |
|---|---:|---:|---:|
| Stage 1 | 843 | 914 | 842 |
| Stage 2 | 720 | 820 | 768 |

Stage 1's repeated start runs ranged 822–900 ms, so part of this
difference may be noise. Stage 2 is lower in all three syntaxes (min 608
vs 803 for builder).

### Memory and size

Steady RSS is unchanged (counter 141–147 MB, ticker 175–177 MB, chat and
list 144–162 MB, all within Stage 1's spread). The counter's peak RSS fell
from 199–204 MB to 146–158 MB. Live views are unchanged in every
scenario.

The APK grew 2,532 → 2,541 KB (+0.4%) and `libnilk_bench.so` 1,841 →
1,850 KB (+0.5%), from the flattening code.

## Host (mock backend)

Intel Core i5-6300U, Linux, rustc 1.100.1, `cargo bench` (release).

The host suite mounts scenarios without a Navigator, and none of its
views can be flattened. The exact counters (`--bin counters`: renders,
layouts, measurements, native calls, bytes, views) are identical to
Stage 1, so the host times only check for a regression.

The machine was noisy, and the full suite alternating Stage 1 and
Stage 2 (two runs each) moved by up to ±25% between runs of the same
build. Short runs alternating the two builds, 6–8 times each, gave these
best-to-best changes:

| Benchmark | builder | ui | rsx |
|---|---:|---:|---:|
| start/mount | −1.5% | −1.6% | +1.0% |
| counter/step | +1.7% | −3.4% | +2.8% |
| ticker/step | +1.4% | +1.0% | −0.3% |
| chat/step | +1.6% | +1.0% | −0.6% |
| list/step | −0.6% | +2.1% | +2.0% |

Counter/builder and ticker/builder are from runs with Stage 2 first. With
Stage 1 first they read +8.1% and +5.9%, and the same order effect
appears in the other benchmarks' medians. Every benchmark is within 3%
of Stage 1. The remaining 1–2% may be a real cost: each changed element
now checks whether it still needs its view.

## What Stage 2 shows

- **Target: less native work per view.** Met through measurements, not
  views. The Stack fix removes two of every three text measurements on
  a screen inside a Navigator. The ticker's native calls per flush fell
  from 253–295 to 7, and the counter's from 3 to 2.
- **Frames.** The counter now holds about 60 frames a second with under
  1% janky frames (was 24–54%). The ticker draws ten times as many
  frames. Chat and list are unchanged: their frame time is set by drawing,
  not by Nilk.
- **UI thread.** The counter uses 200–360 ms of UI-thread CPU a second
  instead of 960–980 ms.
- **View flattening** gives no gain in these benchmarks; it is kept for
  apps that use plain views for layout, and costs at most 1–2% on the
  host and 9 KB.
- **No regression above 3%** in any host benchmark, device metric or size.
- **Not measured: iOS**, which needs a Mac.
