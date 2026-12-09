# After Stage 1: one bridge crossing per flush

Stage 1 replaces one native call per backend operation with a command
buffer: all the changes of a flush are encoded into one binary buffer
(`nilk_core::commands`) and applied with one call. On Android that is one
JNI call with a direct `ByteBuffer`, decoded in Kotlin
(`NilkCommands.kt`). Three related changes:

- **Text measurement in one call.** The natural sizes of the texts set
  since the last layout are measured together before layout
  (`Backend::measure_texts`, one JNI call on Android). The text cache is
  looked up without copying the text.
- **Events in one call.** Android queues native events and sends them to
  Rust in one call per looper turn; text events go at once.
- **iOS is unchanged.** `nilk-ios` already calls UIKit directly from Rust
  through objc2, in-process, so there is no bridge to batch.

While Stage 1 was measured, the old path was still in the build behind a
switch (a `dev.nilk.legacyBridge` launch extra), so the two could be
compared on the same APK; the device numbers below come from that build.
Once proven, the switch and the old per-call bridge were removed. On the
host, `NILK_DIRECT_OPS=1` still calls the mock backend directly instead
of through a buffer.

Compared against `baseline.md` (Stage 0) and, on the device, against the
legacy bridge in the same build.

## Host (mock backend)

Intel Core i5-6300U, Linux, rustc 1.100.1, `cargo bench` (release).

The machine was noisier than during the baseline, so the Stage 0 code was
benchmarked again alongside Stage 1, alternating, two runs each. The table
gives the better run of each (criterion estimate and 95% interval, µs).

### Time per step

| Benchmark | Stage 0 | Interval | Stage 1 | Interval | Change |
|---|---:|---:|---:|---:|---:|
| start/builder/mount | 1,612.2 | 1,582.4–1,652.2 | 1,127.8 | 1,118.4–1,138.2 | −30.0% |
| start/ui/mount | 1,114.7 | 1,103.5–1,127.3 | 1,156.3 | 1,145.6–1,167.5 | +3.7% |
| start/rsx/mount | 1,117.1 | 1,104.7–1,130.0 | 1,113.5 | 1,104.1–1,124.1 | −0.3% |
| counter/builder/step | 11.6 | 11.4–11.8 | 11.4 | 11.4–11.5 | −1.0% |
| counter/ui/step | 10.9 | 10.8–11.1 | 11.5 | 11.3–11.8 | +5.4% |
| counter/rsx/step | 11.0 | 10.8–11.2 | 10.9 | 10.8–11.0 | −0.6% |
| ticker/builder/step | 4,741.4 | 4,705.0–4,779.7 | 4,813.6 | 4,766.0–4,864.1 | +1.5% |
| ticker/ui/step | 4,752.6 | 4,701.7–4,811.8 | 4,595.8 | 4,495.6–4,715.4 | −3.3% |
| ticker/rsx/step | 4,728.1 | 4,690.8–4,766.4 | 4,291.1 | 4,253.9–4,330.6 | −9.2% |
| chat/builder/step | 1,053.4 | 1,025.8–1,085.7 | 939.5 | 918.7–968.1 | −10.8% |
| chat/ui/step | 1,025.2 | 1,017.6–1,033.0 | 923.2 | 910.1–942.4 | −9.9% |
| chat/rsx/step | 1,069.4 | 1,056.0–1,083.6 | 921.8 | 914.9–929.2 | −13.8% |
| list/builder/step | 247.3 | 244.4–250.6 | 233.3 | 230.3–236.4 | −5.7% |
| list/ui/step | 249.6 | 246.6–252.9 | 235.2 | 232.2–238.2 | −5.8% |
| list/rsx/step | 245.0 | 241.1–249.9 | 242.9 | 235.1–254.1 | −0.9% |

The three syntaxes emit identical operations, so the spread between their
rows is noise. The two rows above +3% (start/ui, counter/ui) have twins
doing the same work at −30% and −1%. A separate counter-only comparison,
four alternating runs of each, minimum of each:

| Counter step | Stage 0 | Stage 1 | Stage 1, `NILK_DIRECT_OPS=1` |
|---|---:|---:|---:|
| builder | 10.85 µs | 9.81 µs | 9.63 µs |
| ui | 11.11 µs | 9.98 µs | 9.79 µs |
| rsx | 11.16 µs | 9.79 µs | 9.73 µs |

On the host the buffer saves nothing (the mock has no bridge) and costs
the encoding plus the mock's decoding: about 0.1–0.2 µs per counter step.
The rest of Stage 1 (the text cache) makes the step about 10% faster.

### Work per step (`--bin counters`, exact)

Native calls per step, baseline → Stage 1 (all three syntaxes alike):

| Scenario | Mount | Per step | Bytes per step |
|---|---:|---:|---:|
| start | 318 → 2 | – | – |
| counter | 11 → 2 | 3.0 → 3.0 | 21 → 48 |
| ticker | 2,208 → 2 | 592.5 → 8.0 | 8,044 → 13,730 |
| chat | 132 → 10 | 34.7 → 4.7 | 909 → 931 |
| list | 162 → 2 | 37.1 → 3.0 | 1,268 → 1,479 |

The counter's 3 calls are the flush request, one text measurement and the
buffer. The buffer carries more bytes than the per-call arguments did (ids
and lengths spelled out), and those bytes cross once.

## Android device

Redmi 13C (23106RN0DA, MT6769V/CZ), Android 14, arm64-v8a, 90 Hz,
portrait, release build of commit c9b43d0 (Stage 1), 2026-12-09. The same
APK was run with command buffers, then with `--legacy-bridge`, after a
short warm-up run. Medians of 3 runs of 10 s (frames, work) and 10 cold
starts.

### Work per second (rsx; the other syntaxes are alike)

| Scenario | Bridge | Flush ms | Layout ms | Native calls | Calls per flush | UI CPU ms |
|---|---|---:|---:|---:|---:|---:|
| counter | legacy | 928.1 | 802.5 | 2,571 | 3.9 | 980 |
| counter | buffers | 788.8 | 743.5 | 1,674 | 3.0 | 960 |
| ticker | legacy | 961.6 | 619.5 | 4,329 | 865.8 | 990 |
| ticker | buffers | 771.6 | 736.4 | 1,771 | 295.2 | 970 |
| chat | legacy | 70.7 | 10.6 | 310 | 23.8 | 190 |
| chat | buffers | 20.1 | 9.5 | 25 | 2.1 | 170 |
| list | legacy | 70.3 | 11.2 | 416 | 27.7 | 225 |
| list | buffers | 19.0 | 7.8 | 29 | 1.9 | 190 |

Every syntax, flush time per flush (ms), legacy → buffers:

| Scenario | builder | ui | rsx |
|---|---:|---:|---:|
| counter | 1.65 → 1.33 | 1.55 → 1.32 | 1.40 → 1.40 |
| ticker | 192 → 131 | 161 → 130 | 192 → 129 |
| chat | 5.2 → 1.5 | 5.4 → 1.8 | 5.4 → 1.7 |
| list | 4.2 → 1.3 | 4.4 → 1.4 | 4.7 → 1.3 |

### Frames (dumpsys gfxinfo, p50 / p95 ms)

| Scenario | Legacy (builder, ui, rsx) | Buffers (builder, ui, rsx) |
|---|---|---|
| ticker | 950/1,150, 900/1,150, 950/1,150 | 800/1,100, 750/1,050, 750/1,000 |
| chat | 22/31, 13/29, 22/31 | 22/31, 23/30, 22/31 |
| list | 21/29, 21/29, 22/30 | 23/30, 22/26, 22/29 |
| counter | 21/31, 13/30, 24/46 | 15/40, 20/42, 13/38 |

### Cold start (median of 10, ms)

| Bridge | builder | ui | rsx |
|---|---:|---:|---:|
| legacy | 864 | 842 | 833 |
| buffers | 843 | 914 | 842 |

A second pair of start runs, alternating (twice each), gave 829–837 ms
with buffers and 822–900 ms with the legacy bridge: no difference beyond
run-to-run noise.

### Memory and size

Steady RSS 140–160 MB and peak 200–230 MB, as in the baseline, with either
bridge. With the legacy bridge still built in, the APK grew 2,536 → 2,613 KB
(+3.0%) and `libnilk_bench.so` 1,861 → 1,922 KB (+3.3%) since the
baseline: the command buffer encoder and the Kotlin decoder, on top of
the per-call bridge. With the per-call bridge removed
(the merged state), the APK is 2,532 KB (−0.2% vs baseline) and
`libnilk_bench.so` 1,841 KB (−1.1%).

## What Stage 1 shows

- **Target: about one bridge call per frame.**
  - Met for the native-tree changes: chat and list scroll with about 2
    native calls per flush (was 24–28), and every flush applies its changes
    with one call.
  - What's left is text measurement during layout. The ticker still makes
    about 290 calls per flush: its 200 changed texts are measured in one
    batch, but layout then asks for each text's min-content size, one call
    each. That comes from the Navigator (a CSS grid in Taffy, which sizes
    its track from its children's min- and max-content sizes), and Stage 2
    removes it.
- **Target: lower frame times in the ticker and chat.**
  - Ticker: each flush takes 129–131 ms instead of 161–192 ms (−19% to
    −33%), and the median frame takes 750–800 ms instead of 900–950 ms. The
    UI thread is still saturated.
  - Chat: each flush is 3–3.5× faster (1.5–1.8 ms instead of 5.2–5.4 ms)
    and the UI thread is slightly less busy (170–180 ms per second, from
    170–190), but frame times don't change:
    they were already set by drawing and scrolling, not by Nilk's flushes.
- **The counter** spends 0–19% less per flush on the device, depending
  on the syntax. Its
  janky-frame share is the noisiest number here: between 24% and 62%
  across syntaxes and runs with either bridge, overlapping completely.
- **Host time**: faster or within noise in every scenario.
- **Not measured: iOS**, which needs a Mac.
- **Size:** with the legacy bridge removed, the APK and `.so` are slightly
  smaller than the baseline (2,532 vs 2,536 KB; 1,841 vs 1,861 KB).
