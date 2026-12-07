#!/usr/bin/env bash
# Builds the Rust demo for iOS device + Apple-silicon simulator, packages it
# as platforms/ios/Frameworks/NilkFFI.xcframework, and generates the Xcode
# project.
#
#   scripts/build-ios.sh              # debug, examples/counter
#   scripts/build-ios.sh --release    # release
#   APP=hello scripts/build-ios.sh    # another example (crate nilk-<APP>)
#
# Requires: macOS with Xcode (and its command-line tools), the Rust targets
# aarch64-apple-ios + aarch64-apple-ios-sim (installed by rust-toolchain.toml),
# and optionally xcodegen (brew install xcodegen).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
IOS_DIR="$ROOT/platforms/ios"
XCFRAMEWORK="$IOS_DIR/Frameworks/NilkFFI.xcframework"
TARGETS=(aarch64-apple-ios aarch64-apple-ios-sim)
export IPHONEOS_DEPLOYMENT_TARGET=15.0   # must match project.yml
APP="${APP:-counter}"
export NILK_APP="$APP"                   # read by project.yml (bundle id)
LIB="libnilk_${APP}.a"

PROFILE=debug
CARGO_FLAGS=()
if [[ "${1:-}" == "--release" ]]; then
    PROFILE=release
    CARGO_FLAGS+=(--release)
fi

cd "$ROOT"
XC_ARGS=()
for target in "${TARGETS[@]}"; do
    echo "==> Building nilk-$APP ($PROFILE) for $target"
    cargo build -p "nilk-$APP" --lib --target "$target" "${CARGO_FLAGS[@]}"
    XC_ARGS+=(-library "$ROOT/target/$target/$PROFILE/$LIB"
              -headers "$IOS_DIR/include")
done

# Image.asset("x.png") reads assets/x.png in the app bundle.
echo "==> Copying examples/$APP/assets"
rm -rf "$IOS_DIR/assets"
mkdir -p "$IOS_DIR/assets"
if [[ -d "$ROOT/examples/$APP/assets" ]]; then
    cp -R "$ROOT/examples/$APP/assets/." "$IOS_DIR/assets/"
fi

echo "==> Creating $XCFRAMEWORK"
rm -rf "$XCFRAMEWORK"
mkdir -p "$(dirname "$XCFRAMEWORK")"
xcodebuild -create-xcframework "${XC_ARGS[@]}" -output "$XCFRAMEWORK"

if command -v xcodegen >/dev/null; then
    echo "==> Generating Xcode project"
    (cd "$IOS_DIR" && xcodegen generate --quiet)
    echo "==> Open: $IOS_DIR/NilkHello.xcodeproj"
else
    echo "xcodegen not found: run 'brew install xcodegen' then 'cd platforms/ios && xcodegen generate'"
fi
