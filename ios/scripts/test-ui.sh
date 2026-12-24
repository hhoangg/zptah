#!/usr/bin/env bash
# Unit tests of ios/UI (policy, formatting, lists, JSON mapping, icons) and taps through the sample app, in the
# simulator. Mac only. Prints how many tests ran; the full log is in the build folder.
#   ZPTAH_SHOTS=<folder>  also saves pictures of the steps
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/build-dir.sh"
require_free_mac
(cd "$IOS" && xcodegen generate --quiet)
sim=$(simulator)
trap 'xcrun simctl shutdown "$sim" 2>/dev/null || true' EXIT
[ -n "${ZPTAH_SHOTS:-}" ] && export TEST_RUNNER_ZPTAH_SHOTS=$ZPTAH_SHOTS
LOG=$BUILD_DIR/test-ui.log; mkdir -p "$BUILD_DIR"
status=0
xcodebuild -project "$IOS/Zptah.xcodeproj" -scheme ZptahSample -configuration Debug -destination "id=$sim" \
  -derivedDataPath "$DERIVED" -parallel-testing-enabled NO CODE_SIGNING_ALLOWED=NO test >"$LOG" 2>&1 || status=$?
grep -E ": error:|Executed [0-9]+ test|Test run with|TEST (SUCCEEDED|FAILED)" "$LOG" || true
[ "$status" = 0 ] || echo "log: $LOG" >&2
exit "$status"
