#!/usr/bin/env python3
"""Launches examples/notes on an Android device or emulator and taps through
it: a button, a text field, a pushed screen, back, and the tabs.

    cargo nilk build android --app examples/notes --abi x86_64
    python3 scripts/android-smoke.py <the .apk>

Fails if a step doesn't show what it should, or if the app crashes, stops
responding or logs a Rust panic (those are caught, so the app stays up).
Needs only `adb`, with one device connected. `--out` is where the log and a
screenshot of each step go.
"""

import argparse
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path

APP = "dev.nilk.notes"
ACTIVITY = f"{APP}/dev.nilk.NilkActivity"
# How long a screen may take to appear: emulators in CI are slow.
TIMEOUT = 30.0


class Failed(Exception):
    pass


def adb(*args, check=True):
    done = subprocess.run(["adb", *args], capture_output=True, timeout=120)
    if check and done.returncode != 0:
        raise Failed(f"adb {' '.join(args)}: {done.stderr.decode(errors='replace')}")
    return done.stdout


def shell(*args, check=True):
    return adb("shell", *args, check=check).decode(errors="replace").strip()


def nodes():
    """The views on screen; none while the screen is still changing."""
    xml = adb("exec-out", "uiautomator", "dump", "/dev/tty", check=False).decode(errors="replace")
    end = xml.rfind("</hierarchy>")
    if end < 0:
        return []
    return list(ET.fromstring(xml[xml.index("<?xml") : end + len("</hierarchy>")]).iter("node"))


def named(text):
    """Matches a view by its text or label; buttons may show it in capitals."""
    return lambda n: text.lower() in (n.get("text").lower(), n.get("content-desc").lower())


def field(index):
    """Matches the text field at `index`, from the top."""
    seen = iter(range(100))
    return lambda n: n.get("class").endswith("EditText") and next(seen) == index


def find(what, match):
    """The view `match()` accepts, waiting for it to appear."""
    deadline = time.monotonic() + TIMEOUT
    while time.monotonic() < deadline:
        check_app()
        accepts = match()
        found = next((n for n in nodes() if accepts(n)), None)
        if found is not None:
            return found
        time.sleep(0.5)
    raise Failed(f"{what} did not appear in {TIMEOUT:.0f} s")


def see(text):
    return find(f'"{text}"', lambda: named(text))


def tap(node):
    left, top, right, bottom = map(int, re.findall(r"\d+", node.get("bounds")))
    shell("input", "tap", str((left + right) // 2), str((top + bottom) // 2))


def check_app():
    """Fails if the app crashed, stopped responding or caught a panic."""
    log = adb("logcat", "-d", "-v", "brief", check=False).decode(errors="replace")
    for line in log.splitlines():
        if (
            "Rust panic:" in line
            or "panic caught at FFI boundary" in line
            or f"ANR in {APP}" in line
            or f"Process: {APP}," in line  # FATAL EXCEPTION
            or f">>> {APP} <<<" in line  # a native crash
        ):
            raise Failed(f"the app failed: {line}")


def steps():
    """Each step's name, once it has happened."""
    see("1 notes")
    yield "launched"

    tap(see("New"))
    see("New note")
    tap(find("the title field", lambda: field(0)))
    shell("input", "text", "Smoke")
    see("Smoke")
    yield "typed"

    tap(see("Save"))
    see("Note saved.")
    see("2 notes")
    yield "saved"

    tap(see("Smoke"))
    see("Edit note")
    yield "pushed"

    shell("input", "keyevent", "KEYCODE_BACK")
    see("2 notes")
    yield "back"

    tap(see("About"))
    see("Nilk notes")
    yield "tabs"


def main():
    args = argparse.ArgumentParser(description="Smoke-tests examples/notes on Android.")
    args.add_argument("apk", type=Path)
    args.add_argument("--out", type=Path, default=Path("target/android-smoke"))
    args = args.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)

    def screenshot(name):
        (args.out / f"{name}.png").write_bytes(adb("exec-out", "screencap", "-p", check=False))

    try:
        # A fresh install: no notes or screens left from another run.
        adb("uninstall", APP, check=False)
        adb("install", str(args.apk))
        adb("logcat", "-c")
        shell("am", "start", "-W", "-n", ACTIVITY)
        pid = shell("pidof", APP, check=False)
        for number, step in enumerate(steps(), 1):
            print(f"ok   {step}", flush=True)
            screenshot(f"{number}-{step}")
        check_app()
        if not pid or shell("pidof", APP, check=False) != pid:
            raise Failed("the app's process ended")
    except Failed as why:
        print(f"FAIL {why}", flush=True)
        screenshot("failed")
        return 1
    finally:
        log = adb("logcat", "-d", check=False)
        (args.out / "logcat.txt").write_bytes(log)
    print("The app works.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
