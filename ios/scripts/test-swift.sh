#!/usr/bin/env bash
# Tests the app's pure Swift logic (no UIKit, Keychain or Rust) on a Mac, without a simulator:
# compiles App/Sources/LinkRouting.swift with Tests/LinkRouting/main.swift into a command-line binary.
# Usage: ios/scripts/test-swift.sh
set -euo pipefail
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
OUT=$IOS/.local/swift-tests; mkdir -p "$OUT"
xcrun swiftc -O -o "$OUT/link-routing-tests" "$IOS/App/Sources/LinkRouting.swift" "$IOS/Tests/LinkRouting/main.swift"
"$OUT/link-routing-tests"
