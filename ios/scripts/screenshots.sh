#!/usr/bin/env bash
# Rebuilds the screenshots of the sample app and puts each one next to its Figma export.
#   ios/scripts/screenshots.sh [--design DIR] [--out DIR] [--no-build]
#     --design  folder with the exports S01.png, S02.png, ... (without it: screenshots only)
#     --out     default ios/.local/screens
# Writes <screen>.png, <screen>-vs-figma.png, five-screens.png and, for the states without a comparison, extra-*.png.
# Mac only. Uses one simulator, shuts it down when done, and refuses to run next to another build.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/build-dir.sh"
design=; out=$IOS/.local/screens; build=1
while [ $# -gt 0 ]; do
  case $1 in
    --design) design=$2; shift 2 ;;
    --out) out=$2; shift 2 ;;
    --no-build) build=0; shift ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
mkdir -p "$out"
sim=$(simulator)
APP=$DERIVED/Build/Products/Debug-iphonesimulator/ZptahSample.app
if [ "$build" = 1 ]; then
  require_free_mac
  (cd "$IOS" && xcodegen generate --quiet)
  xcodebuild -project "$IOS/Zptah.xcodeproj" -scheme ZptahSample -configuration Debug -destination "id=$sim" \
    -derivedDataPath "$DERIVED" -quiet CODE_SIGNING_ALLOWED=NO build
fi
[ -d "$APP" ] || { echo "error: no app at $APP" >&2; exit 1; }

trap 'xcrun simctl shutdown "$sim" 2>/dev/null || true' EXIT
xcrun simctl bootstatus "$sim" -b >/dev/null
xcrun simctl ui "$sim" appearance dark
xcrun simctl status_bar "$sim" override --time 9:41 --dataNetwork 5g --cellularMode active --cellularBars 4 --batteryState discharging --batteryLevel 80
xcrun simctl install "$sim" "$APP"

shot() { # file, then launch arguments
  local file=$1; shift
  xcrun simctl launch --terminate-running-process "$sim" app.zptah.ios.sample -hideSampleTag YES "$@" >/dev/null
  sleep "${ZPTAH_SHOT_DELAY:-3}"
  xcrun simctl io "$sim" screenshot --type=png "$out/$file.png" >/dev/null 2>&1
}
xcrun simctl launch "$sim" app.zptah.ios.sample >/dev/null; sleep 6 # the first launch after an install is slow
pairs=()
for entry in home:S01 sessions:S02 inbox:S03 settings:S06 chat:S04; do
  screen=${entry%%:*}
  shot "$screen" -screen "$screen"
  pairs+=("$out/$screen.png" "$design/${entry##*:}.png")
done
shot extra-solid-glass -screen home -solidGlass YES
shot extra-offline -screen home -scenario offline
shot extra-loading -screen home -scenario loading
shot extra-empty-inbox -screen inbox -scenario empty
shot extra-read-only-chat -screen chat -scenario readOnly
xcrun simctl ui "$sim" content_size accessibility-large
shot extra-large-text -screen home
xcrun simctl ui "$sim" content_size large
if [ -n "$design" ]; then
  xcrun swift "$IOS/scripts/compare-screens.swift" "$out" "${pairs[@]}"
fi
echo "screenshots: $out"
