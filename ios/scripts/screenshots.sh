#!/usr/bin/env bash
# Rebuilds the screenshots of the sample app and puts each one next to its Figma export.
#   ios/scripts/screenshots.sh [--design DIR] [--out DIR] [--no-build] [--screens "s05 s27"]
#     --screens only these design screens of phase 3 (without the five main ones and the extra states)
#     --design  folder with the exports S01.png, S02.png, ... (without it: screenshots only)
#     --out     default ios/.local/screens
# Writes <screen>.png, <screen>-vs-figma.png, overview.png and, for the states without a comparison, extra-*.png.
# Mac only. Uses one simulator, shuts it down when done, and refuses to run next to another build.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/build-dir.sh"
design=; out=$IOS/.local/screens; build=1; only=
# The design screens of phase 3 that are built, by part.
parts="s05 s27 s29 s30 s31 s38 s62 s154 s155 s156 s157 s160 s161 s162 s163 s164 s08 s26 s28 s32 s33 s34 s35 s36 s158 s159 s187 s15 s53 s54 s55 s56 s57 s58 s59 s92 s93 s94 s95 s96 s97 s98 s173 s174 s175 s176 s14 s60 s61 s63 s64 s65 s190 s191 s192 s193 s194 s195 s196 s197 s07 s09 s10 s11 s13 s19 s20 s25 s145 s146 s147 s148 s149 s150 s151 s152 s153 s39 s40 s41 s42 s43 s44 s45 s46 s47 s48 s49 s50 s51 s52 s165 s166 s167 s168 s37 s169 s170 s171 s172 s21 s114 s115 s116 s117 s118 s119 s120 s121 s122 s12 s16 s17 s18 s22 s23 s24 s131 s132 s133 s134 s135 s136 s137 s138 s139 s140 s141 s142 s143 s144 s80 s81 s99 s100 s101 s102 s103 s104 s105 s106 s107 s108 s109 s110 s111 s112 s113 s290 s291 s292 s293 s294 s295 s296 s66 s67 s88 s202 s203 s68 s69 s70 s90 s198 s199 s200 s201 s77 s214 s215 s216 s83 s218 s84 s127 s128 s129 s123 s124 s130 s125 s126 s213 s78 s79 s82 s85 s86 s87 s211 s212 s217 s219 s220 s221 s222 s71 s72 s89 s204 s205 s206 s73 s74 s91 s177 s178 s179 s180 s181 s182 s183 s184 s185 s186 s188 s189 s207 s208 s209 s229 s230 s231 s228 s252 s253 s254 s255 s256 s257 s258 s259 s260 s261 s262 s263 s264 s265 s266 s267 s268 s269 s270 s271 s272 s282 s283 s284 s285 s286 s287 s288 s297"
while [ $# -gt 0 ]; do
  case $1 in
    --design) design=$2; shift 2 ;;
    --out) out=$2; shift 2 ;;
    --no-build) build=0; shift ;;
    --screens) only=$2; shift 2 ;;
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
# The design's clock is 12-hour ("9:41"); the status bar takes it from the simulator's region at boot.
if [ "$(xcrun simctl spawn "$sim" defaults read -g AppleLocale 2>/dev/null)" != en_US ]; then
  xcrun simctl spawn "$sim" defaults write -g AppleLocale en_US
  xcrun simctl shutdown "$sim"; xcrun simctl bootstatus "$sim" -b >/dev/null
fi
xcrun simctl ui "$sim" appearance dark
# A new simulator covers the keyboard with a tip the first time.
xcrun simctl spawn "$sim" defaults write com.apple.keyboard.preferences DidShowContinuousPathIntroduction -bool true
# A new simulator keeps the keyboard down once it has seen the Mac's keys.
xcrun simctl spawn "$sim" defaults write com.apple.keyboard.preferences AutomaticMinimizationEnabled -bool false
# The design draws the keyboard without the row of suggestions.
xcrun simctl spawn "$sim" defaults write com.apple.keyboard.preferences KeyboardPrediction -bool false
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
if [ -z "$only" ]; then
for entry in home:S01 sessions:S02 inbox:S03 settings:S06 chat:S04; do
  screen=${entry%%:*}
  scenario=full; [ "$screen" = home ] && scenario=homeFrame
  shot "$screen" -screen "$screen" -scenario "$scenario"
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
fi
for screen in ${only:-$parts}; do
  shot "$screen" -screen "$screen"
  number=${screen#s}
  # The exports are S05.png, S154.png: two digits at least.
  pairs+=("$out/$screen.png" "$design/S$number.png")
done
if [ -n "$design" ]; then
  xcrun swift "$IOS/scripts/compare-screens.swift" "$out" "${pairs[@]}"
fi
echo "screenshots: $out"
