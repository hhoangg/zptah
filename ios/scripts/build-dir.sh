# Sourced by the simulator scripts: where Xcode and Cargo put their build output.
# ZPTAH_IOS_BUILD_DIR wins; otherwise ios/.local/build (ignored by git).
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
BUILD_DIR=${ZPTAH_IOS_BUILD_DIR:-$IOS/.local/build}
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$BUILD_DIR/cargo}
DERIVED=$BUILD_DIR/DerivedData
SIM_NAME=${ZPTAH_IOS_SIM:-zptah-iPhone}

require_free_mac() {
  if pgrep -x cargo >/dev/null || pgrep -x rustc >/dev/null || pgrep -x xcodebuild >/dev/null; then
    echo "error: another cargo, rustc or xcodebuild is running; run one build at a time" >&2; exit 1
  fi
  local free; free=$(df -g / | awk 'NR==2 {print $4}')
  if [ "$free" -lt 20 ]; then echo "error: only ${free} GB free on the system disk (20 GB needed)" >&2; exit 1; fi
}

# The id of the simulator the scripts use; made on first use from the newest installed iOS runtime. An iPhone 14: its
# screen (390 x 844, status bar 47) is the closest to the design's frames (393 x 852, status bar 47).
simulator() {
  local id runtime
  id=$(xcrun simctl list devices available | sed -n "s/^ *$SIM_NAME (\([0-9A-F-]*\)).*/\1/p" | head -1)
  if [ -z "$id" ]; then
    runtime=$(xcrun simctl list runtimes | awk '/^iOS/ {print $NF}' | tail -1)
    [ -n "$runtime" ] || { echo "error: no iOS runtime; run xcodebuild -downloadPlatform iOS" >&2; return 1; }
    id=$(xcrun simctl create "$SIM_NAME" com.apple.CoreSimulator.SimDeviceType.iPhone-14 "$runtime")
  fi
  echo "$id"
}
