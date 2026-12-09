# After Stage 3: the runtime on its own thread

Stage 3 moves the Nilk runtime off Android's main thread. Signals,
components, diffing, layout, text measurement and command encoding now
run on a dedicated `nilk` thread (a `HandlerThread` at display priority,
one per process). The main thread does two things:

- **Applies command buffers.** The runtime posts one buffer per update to
  the main `Handler`.
- **Forwards events.** Events are decoded on the main thread and passed
  through a lock-free queue, then handled first on the runtime's next
  call.

Signals stay `!Send`: they never leave the runtime's thread.

How each synchronous call was replaced:

- **Text measurement** runs on the runtime's thread. Each thread has its
  own measuring `TextView`, which Android allows off the main thread.
- **Controls and screen insets** need the live views, so they stay on
  the main thread:
  - **Controls (`View.measure`):** the runtime uses a cached size, or a
    stand-in on first layout. The main thread measures the control after
    applying the buffer and reports the size back. If the size differs,
    the runtime lays out again (`nilk_core::measure_cache`).
  - **Screen insets:** the same scheme, keyed by the safe area.
- **First frame and resizes:** drawing is held (`OnPreDrawListener`)
  until a complete buffer for the new size has been applied, so no
  half-laid-out frame is shown. Each hold has a time limit: 3 s for the
  first frame, 300 ms for a resize and 100 ms for a measurement.
- **Back** is asynchronous: if no screen handles it, the task moves to the
  back afterwards.
- **TextField:** event batches carry a sequence number, so a value the
  runtime sends back does not overwrite typing it has not seen yet.
- **Flushes** wait while a buffer is still on its way to the screen. The
  runtime posts at most about one buffer per displayed frame, however
  often state changes.
- **Saving state** (`onSaveInstanceState`) is the one place the main
  thread waits for the runtime, because Android wants the bundle
  immediately. The wait is at most 200 ms. Without an answer, the state
  isn't saved and a warning is logged.

**Comparison switch:** the launch extra
`dev.nilk.mainThreadRuntime=true` (`run-android.py --main-thread-runtime`)
runs everything on the main thread as in Stage 2.

**Host tests:** `TestApp::detached` and `NILK_DETACHED=1` run the core
the threaded way, with measurements answered after the buffer is
applied. They check that controls and screens end where they would on
the main thread.

**iOS is unchanged.** It still runs the runtime on the main thread. The
core changes are platform-neutral, but the UIKit side needs a Mac to
build and test.

**New scenario:** "busy" scrolls the 10,000-item list while the app spins
the CPU for 50 ms every 100 ms on the runtime's thread.

## Android device

Redmi 13C (23106RN0DA, MT6769V/CZ), Android 14, arm64-v8a, 90 Hz,
portrait, release build, 2026-12-09. Medians of 3 runs of 10 s, plus
3 cold starts per syntax.

The two modes are the same build:

- **Main thread:** with the switch on, which matches Stage 2.
- **Own thread:** the default.

The main-thread run came first. An earlier pair of runs in the other
order overheated the phone and halved the main-thread ticker's frames.
Those runs are not used here.

### Frames (dumpsys gfxinfo, 10 s)

Every syntax. Main thread → own thread:

| Scenario | Syntax | Frames | Janky | p50/p95 ms |
|---|---|---:|---:|---:|
| busy | builder | 383 → 602 | 24.8% → 0.7% | 7/48 → 23/29 |
| busy | ui | 387 → 614 | 24.8% → 0.7% | 7/48 → 23/29 |
| busy | rsx | 385 → 605 | 24.9% → 0.7% | 7/53 → 23/29 |
| counter | builder | 610 → 610 | 0.8% → 0.3% | 25/26 → 19/24 |
| counter | ui | 607 → 610 | 0.8% → 0.5% | 25/26 → 20/24 |
| counter | rsx | 609 → 611 | 0.7% → 0.5% | 25/26 → 21/30 |
| ticker | builder | 106 → 109 | 96.2% → 93.6% | 53/69 → 57/77 |
| ticker | ui | 106 → 110 | 96.2% → 92.7% | 57/65 → 57/73 |
| ticker | rsx | 107 → 112 | 95.3% → 91.1% | 61/69 → 61/73 |
| chat | builder | 614 → 609 | 0.8% → 0.8% | 23/31 → 23/31 |
| chat | ui | 612 → 610 | 0.8% → 0.8% | 23/31 → 23/31 |
| chat | rsx | 604 → 609 | 0.8% → 0.7% | 23/32 → 23/31 |
| list | builder | 608 → 603 | 0.7% → 0.7% | 23/31 → 23/29 |
| list | ui | 606 → 610 | 0.7% → 0.7% | 23/31 → 23/29 |
| list | rsx | 608 → 605 | 0.7% → 0.7% | 23/29 → 23/29 |

**Busy** is the stage's target. With the runtime on the main thread, the
50 ms bursts block scrolling: a quarter of the frames are janky and the
phone draws 385 frames in 10 s. On its own thread, the list scrolls as
it does without the bursts (0.7% janky, 605 frames, p95 29 ms).

The low p50 in main-thread busy (7 ms) comes from frames drawn in a
hurry between bursts. The p95 and the janky share are the meaningful
numbers.

The other scenarios draw as well or slightly better.

Stage 2 (`after-stage-2.md`) is within the main-thread run's spread
everywhere: counter 608–610 frames, ticker 104–107, chat and list
606–613.

### Work per second

Main thread → own thread. "UI CPU" is the main thread's CPU time and
"Runtime CPU" the `nilk` thread's. In the main-thread mode they are the
same thread.

| Scenario | Syntax | Flushes | Flush ms | UI CPU ms | Runtime CPU ms | Process CPU ms |
|---|---|---:|---:|---:|---:|---:|
| busy | builder | 19 → 46 | 510 → 514 | 630 → 180 | — → 520 | 850 → 1,010 |
| busy | ui | 20 → 46 | 511 → 515 | 625 → 175 | — → 520 | 850 → 1,005 |
| busy | rsx | 19 → 45 | 510 → 515 | 630 → 170 | — → 520 | 850 → 990 |
| counter | builder | 113 → 116 | 78 → 143 | 195 → 220 | — → 160 | 445 → 810 |
| counter | ui | 117 → 116 | 80 → 138 | 200 → 230 | — → 160 | 440 → 820 |
| counter | rsx | 113 → 116 | 85 → 141 | 210 → 220 | — → 160 | 490 → 810 |
| ticker | builder | 10 → 10 | 320 → 414 | 860 → 600 | — → 420 | 1,020 → 1,185 |
| ticker | ui | 10 → 10 | 319 → 407 | 880 → 600 | — → 410 | 1,035 → 1,195 |
| ticker | rsx | 10 → 10 | 322 → 403 | 870 → 600 | — → 410 | 1,025 → 1,180 |
| chat | builder | 12 → 47 | 17 → 21 | 165 → 155 | — → 30 | 450 → 470 |
| chat | ui | 12 → 47 | 17 → 21 | 160 → 155 | — → 30 | 460 → 475 |
| chat | rsx | 12 → 45 | 16 → 21 | 165 → 160 | — → 30 | 470 → 480 |
| list | builder | 15 → 63 | 16 → 25 | 180 → 190 | — → 30 | 470 → 525 |
| list | ui | 14 → 64 | 15 → 23 | 180 → 180 | — → 30 | 475 → 510 |
| list | rsx | 15 → 63 | 18 → 23 | 200 → 180 | — → 30 | 490 → 515 |

**Main thread.** It does less where Nilk's work was large:

- **Busy:** −72%. The bursts are gone from the main thread.
- **Ticker:** −31%.

In the counter, chat and list, the main thread's time goes mostly to
Android's own drawing, so it stays about the same. In the counter it is
up 5–15%: the main thread now applies each buffer, and the runtime's
work runs at lower CPU clocks (below).

**The same work takes longer on the runtime's thread.** The counter's
flush time rose from 78–85 to 138–143 ms a second, with the same number
of flushes and the same native calls. Process CPU rose from about 450 to
815 ms a second.

The cause is the CPU clock. Sampled during the counter:

| Mode | Little cores (0–5) | Big cores (6–7) |
|---|---:|---:|
| Main thread | 1,800 MHz | 2,000 MHz |
| Own thread | 1,348 MHz | 1,112 MHz |

Android raises the clock for the main thread's frame work. With the
runtime on another thread, the main thread's load is light and the
governor lowers the clock. Each frame's work still finishes well within
the frame (the janky share went down), so the system's choice is
reasonable.

Things tried that did not raise the clock:

- **Priority:** `THREAD_PRIORITY_URGENT_DISPLAY` for the `nilk` thread.
- **Hint session:** a `PerformanceHintManager` session (API 31+) for the
  `nilk` thread, reporting each flush. It lowers clocks when work comes
  in under the target, which it does here.

Counted in cycles, the counter's runtime work is about 30% higher than on
the main thread: roughly 189 against 144 million cycles a second. Part of
that is real cost:

- the measurement cache;
- copying each buffer into a Java array to hand it over;
- the extra flushes the event wake-ups cause in chat and list (45–64 a
  second instead of 12–15, many of them nearly empty).

### Cold start (median of 3, ms)

| | builder | ui | rsx |
|---|---:|---:|---:|
| Stage 2 (median of 10) | 720 | 820 | 768 |
| Stage 3, main thread | 740 | 709 | 793 |
| Stage 3, own thread | 736 | 669 | 715 |

The first frame waits for the first complete layout, as on the main
thread. Starts are within the spread of earlier runs (Stage 1 ranged
822–900 ms between repeated runs).

### Memory and size

**Memory:**
- **Steady RSS** is about the same in both modes and as in Stage 2:
  - counter: 137–144 MB on the main thread, 144 MB on its own thread
    (Stage 2: 141–147 MB);
  - ticker: 174–175 and 170 MB (Stage 2: 175–177 MB);
  - chat and list: 150–160 MB.
- **Peak RSS** is the same in both modes.
- **Live views** are the same in both modes.

**Size:** measured on the counter example (`cargo nilk build android
--release`, arm64-v8a), because the bench app also gained the busy
scenario:

| | Stage 2 | Stage 3 | Change |
|---|---:|---:|---:|
| APK | 2,196,170 B | 2,227,434 B | +1.4% |
| `libnilk_counter.so` | 1,488,704 B | 1,519,968 B | +2.1% |

The first Stage 3 build was +5.6% (`.so`). Two changes brought it under
3%:

- one shared copy of the per-call body instead of one copy in every JNI
  entry point;
- a small lock-free stack for events instead of `std::sync::mpsc`, which
  compiles all three of its channel kinds.

The bench app's APK went from 2,541 to 2,575 KB, and its `.so` from 1,850
to 1,884 KB.

## Host (mock backend)

Intel Core i5-6300U, Linux, rustc 1.100.1, `cargo bench` (release).

The host suite runs the core on the calling thread as before, so it
checks for a regression from the new core hooks:

- `forget_measure` on content changes;
- the detached batch mode.

The exact counters (`--bin counters`) are identical to Stage 2.

Results from alternating the Stage 2 and Stage 3 builds:

- **All but start:** 8 rounds, half with each build first. Every
  benchmark is within ±2% of Stage 2.
- **Start:** 16 rounds. The results are noise:

| Benchmark | best | median |
|---|---:|---:|
| start/builder/mount | +3.1% | −6.5% |
| start/rsx/mount | −7.9% | +3.9% |
| start/ui/mount | +5.0% | +0.5% |

No change above 3% shows in both the best and the median.

The host tests run the whole `nilk` suite a second time with
`NILK_DETACHED=1`: all 141 pass.

## What Stage 3 shows

- **Target: smooth scrolling while the app works hard.** Met. In busy,
  janky frames fall from 25% to 0.7%, and the phone draws 605 frames
  instead of 385.
- **Target: main-thread work drops sharply.** Met where Nilk's work was
  large: −72% in busy, −31% in the ticker. Where drawing dominates
  (counter, chat, list), the main thread's time is about unchanged.
- **Every other scenario draws as well or better.**
- **The runtime's work takes longer on its own thread:** +65–75% flush
  time in the counter, +27% in the ticker. That is mostly the system
  choosing lower clocks once the main thread is light. Counted in cycles,
  the counter's work is about 30% higher. This is above the 3% rule, on a
  metric that moved off the main thread. Whether that trade is right is
  a decision for review.
- **Waits on the main thread:** only `onSaveInstanceState` (at most
  200 ms).
- **Kept on the main thread:** measuring controls and screen insets,
  answered after each buffer is applied.
- **Not done: iOS.** It needs a Mac.
