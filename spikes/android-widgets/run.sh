#!/usr/bin/env bash
# Spike for #173: builds the counter example three ways and compares them.
#
#   control  the backend as on main (android.widget.Button)
#   drawn    Button as a plain View that draws itself (drawn.patch)
#   compose  Button as a Material 3 Compose button (compose.patch)
#
#   spikes/android-widgets/run.sh            # build, print APK and dex sizes
#   spikes/android-widgets/run.sh --device   # also time cold starts (adb)
#
# Not for merging: the patches apply to the Gradle project cargo-nilk
# generates, in target/, which is overwritten on every build.
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
RUNS=${RUNS:-10}
PKG=dev.nilk.counter

cargo build -q -p cargo-nilk --release
(cd examples/counter && "$ROOT/target/release/cargo-nilk" nilk build android --release)

GEN=target/nilk/nilk-counter/android
for v in control drawn compose; do
    rm -rf "target/spike-$v"
    rsync -a --exclude build --exclude .gradle "$GEN/" "target/spike-$v/"
    if [ "$v" != control ]; then
        (cd "target/spike-$v" && patch -s -p1 < "$ROOT/spikes/android-widgets/$v.patch")
    fi
    (cd "target/spike-$v" && ./gradlew -q assembleRelease)
done

echo
printf '%-8s %12s %18s\n' variant "APK (B)" "classes.dex (B, deflated)"
for v in control drawn compose; do
    apk=target/spike-$v/app/build/outputs/apk/release/app-release.apk
    dex=$(unzip -lv "$apk" | awk '$8 == "classes.dex" { print $3 }')
    printf '%-8s %12s %18s\n' "$v" "$(stat -c %s "$apk")" "$dex"
done

[ "${1:-}" = --device ] || exit 0

# Cold start: `am start -W -S` TotalTime (launch to first frame drawn),
# median of $RUNS, as benches/run-android.py measures it.
echo
for v in control drawn compose; do
    adb install -r -d "target/spike-$v/app/build/outputs/apk/release/app-release.apk" > /dev/null
    adb shell am start -W -S -n "$PKG/dev.nilk.NilkActivity" > /dev/null # first run compiles
    times=()
    for _ in $(seq "$RUNS"); do
        t=$(adb shell am start -W -S -n "$PKG/dev.nilk.NilkActivity" | awk '/TotalTime/ { print $2 }')
        times+=("$t")
        sleep 1
    done
    median=$(printf '%s\n' "${times[@]}" | sort -n | awk '{ a[NR] = $1 } END { print a[int((NR + 1) / 2)] }')
    echo "$v cold start: median ${median} ms of $RUNS (${times[*]})"
done
adb shell am force-stop "$PKG"
