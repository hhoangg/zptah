#!/usr/bin/env bash
# Tests the app's pure Swift logic (no UIKit, Keychain or Rust) on a Mac, without a simulator:
# compiles App/Sources/LinkRouting.swift with Tests/LinkRouting/main.swift into a command-line binary.
# Then maps what a real desktop sent (Tests/WireFixtures/samples, written by test-live.sh) with UI/Sources/ZptahWire.
# Usage: ios/scripts/test-swift.sh
set -euo pipefail
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
OUT=$IOS/.local/swift-tests; mkdir -p "$OUT"
xcrun swiftc -O -o "$OUT/link-routing-tests" "$IOS/App/Sources/LinkRouting.swift" "$IOS/Tests/LinkRouting/main.swift"
"$OUT/link-routing-tests"

# ZptahWire uses the model types of ZptahUI, which needs UIKit: built for Mac Catalyst, both run on the Mac as they are.
# The first build takes about a minute.
SDK=$(xcrun --sdk macosx --show-sdk-path)
CATALYST=$SDK/System/iOSSupport
FLAGS=(-swift-version 5 -target "$(uname -m)-apple-ios17.0-macabi" -sdk "$SDK" -Fsystem "$CATALYST/System/Library/Frameworks"
  -I "$CATALYST/usr/lib/swift" -L "$CATALYST/usr/lib/swift" -L "$CATALYST/usr/lib" -I . -L .)
LIBRARY=(-parse-as-library -emit-module -emit-library -static)
cd "$OUT"
# What the package manager would generate for the resources; the tests load none.
printf 'import Foundation\nextension Bundle { static let module = Bundle.main }\n' > Module.swift
SOURCES=()
while IFS= read -r file; do SOURCES+=("$file"); done < <(find "$IOS/UI/Sources/ZptahUI" -name '*.swift')
if [ ! -f libZptahUI.a ] || [ -n "$(find "$IOS/UI/Sources/ZptahUI" -newer libZptahUI.a)" ]; then
  xcrun swiftc "${FLAGS[@]}" "${LIBRARY[@]}" -module-name ZptahUI -o libZptahUI.a Module.swift "${SOURCES[@]}"
fi
xcrun swiftc "${FLAGS[@]}" "${LIBRARY[@]}" -module-name ZptahWire -o libZptahWire.a "$IOS"/UI/Sources/ZptahWire/*.swift
# The question parser sits in ChatModel.swift, next to code that needs the Rust core.
{ echo "import Foundation"; sed -n '/^struct QuestionPrompt {/,/^}/p' "$IOS/App/Sources/ChatModel.swift"; } > QuestionPrompt.swift
xcrun swiftc "${FLAGS[@]}" -lZptahWire -lZptahUI -o wire-fixture-tests "$IOS/Tests/WireFixtures/main.swift" QuestionPrompt.swift
./wire-fixture-tests "$IOS/Tests/WireFixtures/samples"
