#!/usr/bin/env bash
# Unsigned Release IPA for LiveContainer or SideStore (they sign it with your own certificate).
#   ios/dist/Zptah.ipa and ios/dist/Zptah-ipa.zip (the zip is safe to AirDrop)
# Usage: ios/scripts/build-ipa.sh [--skip-rust] [--extensions]
# The share sheet and the widgets need the paid Apple program (app group), so they are left out of the IPA unless
# --extensions is given. LiveContainer does not run extensions.
set -euo pipefail
extensions=0; skip=0
for a in "$@"; do
  case $a in
    --skip-rust) skip=1 ;;
    --extensions) extensions=1 ;;
    *) echo "unknown argument $a" >&2; exit 2 ;;
  esac
done
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[ "$skip" = 1 ] || "$IOS/scripts/build-rust.sh"
if pgrep -x xcodebuild >/dev/null; then echo "error: xcodebuild is already running" >&2; exit 1; fi
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}
cd "$IOS"
xcodegen generate --quiet
B=$IOS/.local/ipa-build; rm -rf "$B"
xcodebuild -project Zptah.xcodeproj -scheme Zptah -configuration Release -destination 'generic/platform=iOS' \
  -derivedDataPath "$B" CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY="" build | tail -3
APP=$B/Build/Products/Release-iphoneos/Zptah.app
[ -d "$APP" ] || { echo "error: no app at $APP" >&2; exit 1; }
mkdir -p "$B/pkg/Payload" dist; cp -R "$APP" "$B/pkg/Payload/"
[ "$extensions" = 1 ] || rm -rf "$B/pkg/Payload/Zptah.app/PlugIns"
rm -f dist/Zptah.ipa dist/Zptah-ipa.zip
(cd "$B/pkg" && zip -qry "$IOS/dist/Zptah.ipa" Payload)
(cd dist && zip -q Zptah-ipa.zip Zptah.ipa)
rm -rf "$B"   # do not leave a built .app behind
echo "IPA: $IOS/dist/Zptah.ipa"
echo "AirDrop-safe: $IOS/dist/Zptah-ipa.zip"
