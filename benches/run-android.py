#!/usr/bin/env python3
"""Runs the bench app (examples/bench) on an Android device and writes the
results as Markdown.

    benches/run-android.py [--device SERIAL] [--runs N] [--seconds S]
                           [--skip-build] [--skip-install]
                           [--main-thread-runtime]
                           [--only SCENARIO,...] [--out FILE]

Needs adb, and a device that is awake and unlocked; the script keeps the
screen on while it runs by sending wake-ups, and changes no settings.

What it measures, per scenario and syntax:

- start: `am start -W` TotalTime (launch to first frame drawn), median of
  --runs for each kind of launch: cold (the app is stopped before each
  run), warm (the process is running, the activity is created again) and
  hot (back from the background after Home). A run Android reports as
  another kind (LaunchState) is left out and counted.
- counter, ticker: --seconds of updates. chat, list, busy: --seconds of
  swipes (and, for chat, a message every 200 ms; for busy, the runtime
  computes for 50 ms every 100 ms).
  - frames: `dumpsys gfxinfo` after a reset (p50/p90/p95/p99 frame time,
    janky frames: frames that missed their deadline);
  - from the app's NILK_BENCH lines (see examples/bench/src/report.rs),
    the per-second median of ticks, flushes, flush time, renders, native
    calls and bytes, CPU of the UI (main) thread, of the runtime's thread
    and of the process; peak and steady memory.

The Nilk runtime runs on its own thread; --main-thread-runtime launches the
app with it on the main thread instead (the `dev.nilk.mainThreadRuntime`
extra), to compare.
- the size of the app's .so and of the APK.

Device numbers vary from run to run; each row says how many runs it is a
median of. Compare stages only with the same device, build and settings.
"""

import argparse
import datetime
import json
import re
import statistics
import subprocess
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PKG = "dev.nilk.bench"
ACTIVITY = f"{PKG}/dev.nilk.NilkActivity"
SCENARIOS = ["start", "counter", "ticker", "chat", "list", "busy"]
SYNTAXES = ["builder", "ui", "rsx"]
WARMUP = 2.0


def sh(args, check=True):
    out = subprocess.run(args, capture_output=True, text=True)
    if check and out.returncode != 0:
        sys.exit(f"failed: {' '.join(args)}\n{out.stdout}{out.stderr}")
    return out.stdout


class Device:
    def __init__(self, serial, main_thread_runtime=False):
        self.base = ["adb"] + (["-s", serial] if serial else [])
        self.extra = " --ez dev.nilk.mainThreadRuntime true" if main_thread_runtime else ""

    def shell(self, cmd, check=True):
        return sh(self.base + ["shell", cmd], check)

    def adb(self, *args):
        return sh(self.base + list(args))

    def prop(self, name):
        return self.shell(f"getprop {name}").strip()

    def wake(self):
        self.shell("input keyevent KEYCODE_WAKEUP")

    def check_unlocked(self):
        self.wake()
        locked = self.shell("dumpsys window | grep -E 'mDreamingLockscreen=true|isKeyguardShowing=true'", check=False)
        if locked.strip():
            sys.exit("The device is locked: unlock it and run again.")

    def screen(self):
        m = re.search(r"(\d+)x(\d+)", self.shell("wm size"))
        return int(m.group(1)), int(m.group(2))

    def rotation(self):
        m = re.search(r"mCurrentOrientation=(\d)", self.shell("dumpsys display", check=False))
        return int(m.group(1)) if m else 0

    def refresh_rate(self):
        rates = [float(r) for r in re.findall(r"refreshRateOverride ([\d.]+)",
                                              self.shell("dumpsys display", check=False))]
        return max(rates) if rates and max(rates) > 0 else None

    def require_portrait(self):
        """Waits (up to a minute) for the phone to be upright. The script
        doesn't lock the rotation: that would change a setting."""
        if self.rotation() == 0:
            return
        print("The phone is not upright: turn it to portrait to continue…", flush=True)
        for _ in range(60):
            time.sleep(1)
            self.wake()
            if self.rotation() == 0:
                time.sleep(1)
                return
        sys.exit("The phone stayed in landscape: results would not be comparable.")

    def open(self, url, wait=False, stop=True, flags=""):
        cmd = (f"am start {'-W ' if wait else ''}{'-S ' if stop else ''}{flags}"
               f"-a android.intent.action.VIEW -d {url} -n {ACTIVITY}{self.extra}")
        return self.shell(cmd)

    def resume(self):
        """Brings the app's task to the front, as its launcher icon does."""
        return self.shell(f"am start -W -a android.intent.action.MAIN "
                          f"-c android.intent.category.LAUNCHER -n {ACTIVITY}")


def build(device):
    abi = device.prop("ro.product.cpu.abi") or "arm64-v8a"
    print(f"building the release APK for {abi}…", flush=True)
    sh(["cargo", "run", "-q", "-p", "cargo-nilk", "--", "nilk", "build", "android",
        "--release", "--app", str(ROOT / "examples/bench"), "--abi", abi])


def apk_path():
    apks = sorted((ROOT / "target/nilk").glob("nilk-bench/android/app/build/outputs/apk/release/*.apk"))
    if not apks:
        sys.exit("no release APK: run without --skip-build")
    return apks[-1]


def sizes(apk):
    with zipfile.ZipFile(apk) as z:
        so = [i for i in z.infolist() if i.filename.endswith("libnilk_bench.so")]
    return {
        "apk_kb": apk.stat().st_size // 1024,
        "so_kb": so[0].file_size // 1024 if so else None,
        "so_compressed_kb": so[0].compress_size // 1024 if so else None,
    }


def launch_time(out, expected):
    """TotalTime from `am start -W` output, or None if the launch wasn't of
    the expected kind. LaunchState is printed by Android 10+; without it,
    the run is trusted."""
    total = re.search(r"TotalTime:\s*(\d+)", out)
    state = re.search(r"LaunchState:\s*(\w+)", out)
    if not total or (state and state.group(1) != expected):
        return None
    return int(total.group(1))


def start_times(device, syntax, runs, kind):
    """Launch times (ms) of `kind`: COLD, WARM or HOT; and how many runs
    were left out because Android reported another kind of launch.

    - COLD: the process is stopped first.
    - WARM: the process stays and the activity is created again
      (`--activity-clear-task` finishes the old one).
    - HOT: the activity is brought back from the background (after Home).
    """
    url = f"nilkbench://start/{syntax}"
    times, skipped = [], 0
    if kind != "COLD":
        # A running process (and, for HOT, an activity) to come back to.
        device.wake()
        device.require_portrait()
        device.open(url, wait=True)
        time.sleep(1.0)
    for _ in range(runs):
        device.wake()
        device.require_portrait()
        if kind == "COLD":
            out = device.open(url, wait=True)
        elif kind == "WARM":
            out = device.open(url, wait=True, stop=False, flags="--activity-clear-task ")
        else:
            device.shell("input keyevent KEYCODE_HOME")
            time.sleep(1.0)
            out = device.resume()
        t = launch_time(out, kind)
        if t is None:
            skipped += 1
        else:
            times.append(t)
        time.sleep(1.0)
    device.shell(f"am force-stop {PKG}")
    return times, skipped


def gfx(device):
    out = device.shell(f"dumpsys gfxinfo {PKG}")
    def num(pattern):
        m = re.search(pattern, out)
        return float(m.group(1)) if m else None
    return {
        "frames": num(r"Total frames rendered:\s*(\d+)"),
        "janky": num(r"Janky frames:\s*(\d+)"),
        "p50": num(r"50th percentile:\s*(\d+)ms"),
        "p90": num(r"90th percentile:\s*(\d+)ms"),
        "p95": num(r"95th percentile:\s*(\d+)ms"),
        "p99": num(r"99th percentile:\s*(\d+)ms"),
    }


def swipe_loop(device, seconds):
    w, h = device.screen()
    x, top, bottom = w // 2, int(h * 0.3), int(h * 0.75)
    end = time.time() + seconds
    down = True
    n = 0
    while time.time() < end:
        a, b = (bottom, top) if down else (top, bottom)
        device.shell(f"input swipe {x} {a} {x} {b} 120")
        n += 1
        if n % 8 == 0:
            down = not down
            device.wake()


def run_scenario(device, scenario, syntax, seconds):
    device.wake()
    device.require_portrait()
    device.adb("logcat", "-c")
    device.open(f"nilkbench://{scenario}/{syntax}")
    time.sleep(WARMUP)
    device.shell(f"dumpsys gfxinfo {PKG} reset")
    if scenario in ("chat", "list", "busy"):
        swipe_loop(device, seconds)
    else:
        end = time.time() + seconds
        while time.time() < end:
            time.sleep(min(3.0, max(0.0, end - time.time())))
            device.wake()
    if device.rotation() != 0:
        sys.exit(f"The phone turned during {scenario}/{syntax}: run again with it upright.")
    frames = gfx(device)
    log = device.adb("logcat", "-d")
    reports = []
    for line in log.splitlines():
        i = line.find("NILK_BENCH {")
        if i >= 0:
            reports.append(json.loads(line[i + len("NILK_BENCH "):]))
    # Seconds after the warm-up.
    reports = [r for r in reports if r["second"] > WARMUP]
    device.shell(f"am force-stop {PKG}")
    return frames, reports


def med(reports, key):
    values = [r[key] for r in reports if key in r]
    return statistics.median(values) if values else None


def fmt(v, digits=0):
    if v is None:
        return "–"
    return f"{v:,.{digits}f}"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--device")
    p.add_argument("--runs", type=int, default=10, help="starts per syntax and kind of launch")
    p.add_argument("--seconds", type=float, default=10.0, help="per update/scroll scenario")
    p.add_argument("--repeat", type=int, default=3,
                   help="runs of each update/scroll scenario, interleaved; medians across them")
    p.add_argument("--skip-build", action="store_true")
    p.add_argument("--skip-install", action="store_true",
                   help="the APK is already installed (MIUI asks on the phone for each install)")
    p.add_argument("--only", help="comma-separated scenarios")
    p.add_argument("--main-thread-runtime", action="store_true",
                   help="run the Nilk runtime on the main thread, to compare")
    p.add_argument("--out", type=Path, help="Markdown file (default: print)")
    a = p.parse_args()

    device = Device(a.device, a.main_thread_runtime)
    device.check_unlocked()
    if not a.skip_build:
        build(device)
    apk = apk_path()
    if not a.skip_install:
        device.adb("install", "-r", str(apk))
    only = a.only.split(",") if a.only else SCENARIOS

    info = {
        "model": device.prop("ro.product.model"),
        "name": device.prop("ro.product.marketname") or device.prop("ro.product.name"),
        "soc": device.prop("ro.soc.model") or device.prop("ro.board.platform"),
        "android": device.prop("ro.build.version.release"),
        "abi": device.prop("ro.product.cpu.abi"),
        "hz": device.refresh_rate(),
        "commit": sh(["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"]).strip(),
        "date": datetime.date.today().isoformat(),
    }
    out = [
        f"Device: {info['name']} ({info['model']}, {info['soc']}), Android {info['android']}, {info['abi']}. "
        f"Display {fmt(info['hz'])} Hz, portrait. Commit {info['commit']}, release build, {info['date']}. "
        f"Runtime: {'main thread' if a.main_thread_runtime else 'own thread'}.",
        "",
    ]

    if "start" in only:
        out += ["### Start (am start -W TotalTime, ms)", "",
                "Cold: the process is stopped first. Warm: the process is running and the "
                "activity is created again. Hot: the app comes back from the background "
                "(after Home). Runs where Android reported another kind of launch are left out.",
                "",
                "| Launch | Syntax | Median | Min | Max | Runs | Left out |",
                "|---|---|---:|---:|---:|---:|---:|"]
        for kind in ["COLD", "WARM", "HOT"]:
            for syntax in SYNTAXES:
                t, skipped = start_times(device, syntax, a.runs, kind)
                print(f"start/{syntax} {kind.lower()}: {t} ({skipped} left out)", flush=True)
                out.append(f"| {kind.lower()} | {syntax} | {fmt(statistics.median(t)) if t else '–'} | "
                           f"{fmt(min(t)) if t else '–'} | {fmt(max(t)) if t else '–'} | "
                           f"{len(t)} | {skipped} |")
        out.append("")

    # Interleaved (every scenario and syntax once, then again) so a slow
    # spell on the device doesn't land on one row only.
    runs = {}
    for r in range(a.repeat):
        for scenario in [s for s in only if s != "start"]:
            for syntax in SYNTAXES:
                frames, reports = run_scenario(device, scenario, syntax, a.seconds)
                print(f"[{r + 1}/{a.repeat}] {scenario}/{syntax}: {frames} ({len(reports)} reports)", flush=True)
                runs.setdefault((scenario, syntax), []).append((frames, reports))
    rows = []
    for (scenario, syntax), results in runs.items():
        frames = {k: statistics.median([f[k] for f, _ in results if f[k] is not None] or [0])
                  for k in results[0][0]}
        reports = [x for _, rs in results for x in rs]
        rows.append((scenario, syntax, frames, reports))

    if rows:
        out += [f"### Frames (dumpsys gfxinfo, median of {a.repeat} runs of {a.seconds:g} s)", "",
                "| Scenario | Syntax | Frames | Janky | p50 ms | p90 ms | p95 ms | p99 ms |",
                "|---|---|---:|---:|---:|---:|---:|---:|"]
        for scenario, syntax, f, _ in rows:
            janky = f"{fmt(f['janky'])} ({100 * f['janky'] / f['frames']:.1f}%)" if f["frames"] else "–"
            out.append(f"| {scenario} | {syntax} | {fmt(f['frames'])} | {janky} | {fmt(f['p50'])} | "
                       f"{fmt(f['p90'])} | {fmt(f['p95'])} | {fmt(f['p99'])} |")
        out += ["", f"### Work per second (median of every second after warm-up, {a.repeat} runs)", "",
                "| Scenario | Syntax | Ticks | Flushes | Flush ms | Layout ms | Renders | Native calls "
                "| Native KB | Calls per flush | UI CPU ms | Runtime CPU ms | Process CPU ms |",
                "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|"]
        for scenario, syntax, _, r in rows:
            flushes = med(r, "flushes")
            calls = med(r, "native_calls")
            per_flush = calls / flushes if calls is not None and flushes else None
            kb = med(r, "native_bytes")
            out.append(
                f"| {scenario} | {syntax} | {fmt(med(r, 'ticks'))} | {fmt(flushes)} | "
                f"{fmt((med(r, 'flush_us') or 0) / 1000, 1)} | {fmt((med(r, 'layout_us') or 0) / 1000, 1)} | "
                f"{fmt(med(r, 'renders'))} | {fmt(calls)} | {fmt(kb / 1024 if kb is not None else None, 1)} | "
                f"{fmt(per_flush, 1)} | {fmt(med(r, 'ui_cpu_ms'))} | {fmt(med(r, 'rt_cpu_ms'))} | "
                f"{fmt(med(r, 'cpu_ms'))} |")
        out += ["", "### Memory (from /proc/self/status)", "",
                "| Scenario | Syntax | Steady RSS MB | Peak RSS MB | Live views |", "|---|---|---:|---:|---:|"]
        for scenario, syntax, _, r in rows:
            steady = med(r[-5:], "rss_kb")
            peak = max((x.get("hwm_kb", 0) for x in r), default=None)
            live = r[-1]["live_views"] if r else None
            out.append(f"| {scenario} | {syntax} | {fmt(steady / 1024 if steady else None, 1)} | "
                       f"{fmt(peak / 1024 if peak else None, 1)} | {fmt(live)} |")

    s = sizes(apk)
    out += ["", "### Size", "",
            f"APK {fmt(s['apk_kb'])} KB; libnilk_bench.so {fmt(s['so_kb'])} KB "
            f"({fmt(s['so_compressed_kb'])} KB compressed in the APK).", ""]

    text = "\n".join(out)
    if a.out:
        a.out.write_text(text)
        print(f"wrote {a.out}")
    else:
        print(text)


if __name__ == "__main__":
    main()
