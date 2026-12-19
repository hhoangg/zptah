#!/usr/bin/env bash
# Builds the Rust core for iOS and generates the Swift bindings:
#   ios/build/ZptahCore.xcframework   static library + C header + module map
#   ios/App/Generated/zptah_ios_core.swift
# Usage: ios/scripts/build-rust.sh [--sim] [--debug]
#   --sim    also build aarch64-apple-ios-sim (needs `rustup target add aarch64-apple-ios-sim`)
#   --debug  debug profile (faster, larger)
# Runs on a Mac only (Xcode). One build at a time: it refuses while cargo, rustc or xcodebuild runs.
set -euo pipefail
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
CORE=$IOS/core
sim=0; profile=release; flag=--release
for a in "$@"; do
  case $a in
    --sim) sim=1 ;;
    --debug) profile=debug; flag= ;;
    *) echo "unknown argument $a" >&2; exit 2 ;;
  esac
done
if pgrep -x cargo >/dev/null || pgrep -x rustc >/dev/null || pgrep -x xcodebuild >/dev/null; then
  echo "error: another cargo, rustc or xcodebuild is running; run one build at a time" >&2; exit 1
fi
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
export IPHONEOS_DEPLOYMENT_TARGET=16.0
targets=(aarch64-apple-ios)
[ "$sim" = 1 ] && targets+=(aarch64-apple-ios-sim)
for t in "${targets[@]}"; do
  rustup target list --installed | grep -qx "$t" || { echo "error: rustup target add $t" >&2; exit 1; }
  (cd "$CORE" && cargo build $flag --lib --target "$t")
done
LIB=libzptah_ios_core.a
# A parent .cargo/config.toml may move the target dir: ask cargo where it is.
TARGET_DIR=$(cd "$CORE" && cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
DEVICE_LIB=$TARGET_DIR/aarch64-apple-ios/$profile/$LIB

# Bindings from the device library's metadata (library mode), with the bindgen built for the host.
GEN=$IOS/App/Generated
rm -rf "$GEN" "$IOS/build/headers"; mkdir -p "$GEN" "$IOS/build/headers"
(cd "$CORE" && cargo run -q --features bindgen --bin uniffi-bindgen -- generate --library "$DEVICE_LIB" --language swift --out-dir "$IOS/build/bindings")
mv "$IOS/build/bindings/zptah_ios_core.swift" "$GEN/"
cp "$IOS/build/bindings/zptah_ios_coreFFI.h" "$IOS/build/headers/"
cp "$IOS/build/bindings/zptah_ios_coreFFI.modulemap" "$IOS/build/headers/module.modulemap"

XC=$IOS/build/ZptahCore.xcframework
rm -rf "$XC"
args=(-library "$DEVICE_LIB" -headers "$IOS/build/headers")
[ "$sim" = 1 ] && args+=(-library "$TARGET_DIR/aarch64-apple-ios-sim/$profile/$LIB" -headers "$IOS/build/headers")
xcodebuild -create-xcframework "${args[@]}" -output "$XC" >/dev/null
echo "xcframework: $XC"
echo "bindings:    $GEN/zptah_ios_core.swift"
