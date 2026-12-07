#!/usr/bin/env bash
# Builds the Rust demo for Android and assembles the APK.
#
#   scripts/build-android.sh            # debug, arm64-v8a + x86_64, examples/counter
#   APP=hello scripts/build-android.sh  # another example (crate nilk-<APP>)
#   scripts/build-android.sh --release  # release
#   ABIS="x86_64" scripts/build-android.sh   # just the emulator ABI (faster)
#
# Requires: cargo-ndk (cargo install cargo-ndk), an Android NDK (found via
# ANDROID_NDK_HOME, or the newest one under $ANDROID_HOME/ndk), JDK 17.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ANDROID_DIR="$ROOT/platforms/android"
JNI_LIBS="$ANDROID_DIR/app/src/main/jniLibs"
ABIS="${ABIS:-arm64-v8a x86_64}"
APP="${APP:-counter}"
API_LEVEL=24   # must match minSdk in app/build.gradle.kts

PROFILE=debug
CARGO_FLAGS=()
GRADLE_TASK=assembleDebug
if [[ "${1:-}" == "--release" ]]; then
    PROFILE=release
    CARGO_FLAGS+=(--release)
    GRADLE_TASK=assembleRelease
fi

TARGET_FLAGS=()
for abi in $ABIS; do TARGET_FLAGS+=(-t "$abi"); done

echo "==> Building nilk-$APP ($PROFILE) for: $ABIS"
rm -rf "$JNI_LIBS"
cd "$ROOT"
cargo ndk "${TARGET_FLAGS[@]}" -P "$API_LEVEL" -o "$JNI_LIBS" \
    build -p "nilk-$APP" "${CARGO_FLAGS[@]}"

echo "==> Assembling APK ($GRADLE_TASK)"
cd "$ANDROID_DIR"
if [[ ! -f local.properties && -n "${ANDROID_HOME:-}" ]]; then
    echo "sdk.dir=$ANDROID_HOME" > local.properties
fi
./gradlew "$GRADLE_TASK" -PnilkApp="$APP"

APK="$ANDROID_DIR/app/build/outputs/apk/$PROFILE/app-$PROFILE.apk"
echo "==> APK: $APK (package dev.nilk.$APP)"
