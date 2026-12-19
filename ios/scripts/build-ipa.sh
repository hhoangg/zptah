#!/usr/bin/env bash
# Unsigned Release IPA for LiveContainer or SideStore (they sign it with your own certificate).
#   ios/dist/Zptah.ipa and ios/dist/Zptah-ipa.zip (the zip is safe to AirDrop)
# Usage: ios/scripts/build-ipa.sh [--skip-rust]
set -euo pipefail
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[ "${1:-}" = --skip-rust ] || "$IOS/scripts/build-rust.sh"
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
rm -f dist/Zptah.ipa dist/Zptah-ipa.zip
(cd "$B/pkg" && zip -qry "$IOS/dist/Zptah.ipa" Payload)
(cd dist && zip -q Zptah-ipa.zip Zptah.ipa)
rm -rf "$B"   # do not leave a built .app behind
echo "IPA: $IOS/dist/Zptah.ipa"
echo "AirDrop-safe: $IOS/dist/Zptah-ipa.zip"
