#!/usr/bin/env bash
# Tests the app's pure Swift logic (no UIKit, no Rust) on a Mac, without a simulator: compiles the files of
# App/Sources that have no other dependency with Tests/<name>/main.swift into command-line binaries.
# Usage: ios/scripts/test-swift.sh
set -euo pipefail
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
OUT=$IOS/.local/swift-tests; mkdir -p "$OUT"
xcrun swiftc -O -o "$OUT/link-routing-tests" "$IOS/App/Sources/LinkRouting.swift" "$IOS/Tests/LinkRouting/main.swift"
"$OUT/link-routing-tests"
xcrun swiftc -O -o "$OUT/link-connection-tests" "$IOS/App/Sources/LinkConnection.swift" "$IOS/App/Sources/PhoneSecrets.swift" "$IOS/Tests/LinkConnection/main.swift"
"$OUT/link-connection-tests"
