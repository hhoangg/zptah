#!/usr/bin/env bash
# Unit tests of the real app target (AppModel, LinkBackend, ChatModel) in the simulator, with a link and a server the
# tests control: no account, no network. Mac only. Needs the Rust core: ios/scripts/build-rust.sh --sim first.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/build-dir.sh"
require_free_mac
[ -d "$IOS/build/ZptahCore.xcframework/ios-arm64-simulator" ] || { echo "error: run ios/scripts/build-rust.sh --sim first" >&2; exit 1; }
(cd "$IOS" && xcodegen generate --quiet)
sim=$(simulator)
trap 'xcrun simctl shutdown "$sim" 2>/dev/null || true' EXIT
LOG=$BUILD_DIR/test-app.log; mkdir -p "$BUILD_DIR"
status=0
# Signed to run locally: without a signature the simulator gives the app no Keychain.
xcodebuild -project "$IOS/Zptah.xcodeproj" -scheme Zptah -configuration Debug -destination "id=$sim" \
  -derivedDataPath "$DERIVED" -parallel-testing-enabled NO CODE_SIGN_IDENTITY=- CODE_SIGN_STYLE=Manual test >"$LOG" 2>&1 || status=$?
grep -E "error:|Executed [0-9]+ test|TEST (SUCCEEDED|FAILED)" "$LOG" | sort -u || true
[ "$status" = 0 ] || echo "log: $LOG" >&2
exit "$status"
