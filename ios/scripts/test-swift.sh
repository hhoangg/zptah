#!/usr/bin/env bash
# Tests the app's pure Swift logic (no UIKit, no Rust) on a Mac, without a simulator: compiles the files of
# App/Sources that have no other dependency with Tests/<name>/main.swift into command-line binaries.
# Then maps what a real desktop sent (Tests/WireFixtures/samples, written by test-live.sh) with UI/Sources/ZptahWire.
# Usage: ios/scripts/test-swift.sh
set -euo pipefail
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
OUT=$IOS/.local/swift-tests; mkdir -p "$OUT"
xcrun swiftc -O -o "$OUT/link-routing-tests" "$IOS/App/Sources/LinkRouting.swift" "$IOS/Tests/LinkRouting/main.swift"
"$OUT/link-routing-tests"
xcrun swiftc -O -o "$OUT/link-connection-tests" "$IOS/App/Sources/LinkConnection.swift" "$IOS/App/Sources/PhoneSecrets.swift" "$IOS/Tests/LinkConnection/main.swift"
"$OUT/link-connection-tests"
xcrun swiftc -O -o "$OUT/account-data-tests" "$IOS/App/Sources/AccountData.swift" "$IOS/Tests/AccountData/main.swift"
"$OUT/account-data-tests"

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
# The Foundation-only base that ZptahUI imports.
xcrun swiftc "${FLAGS[@]}" "${LIBRARY[@]}" -module-name ZptahGroup -o libZptahGroup.a "$IOS"/UI/Sources/ZptahGroup/*.swift
SOURCES=()
while IFS= read -r file; do SOURCES+=("$file"); done < <(find "$IOS/UI/Sources/ZptahUI" -name '*.swift')
if [ ! -f libZptahUI.a ] || [ -n "$(find "$IOS/UI/Sources/ZptahUI" -newer libZptahUI.a)" ]; then
  xcrun swiftc "${FLAGS[@]}" "${LIBRARY[@]}" -module-name ZptahUI -o libZptahUI.a Module.swift "${SOURCES[@]}"
fi
xcrun swiftc "${FLAGS[@]}" "${LIBRARY[@]}" -module-name ZptahWire -o libZptahWire.a "$IOS"/UI/Sources/ZptahWire/*.swift
# The question parser sits in ChatModel.swift, next to code that needs the Rust core.
{ echo "import Foundation"; sed -n '/^struct QuestionPrompt {/,/^}/p' "$IOS/App/Sources/ChatModel.swift"; } > QuestionPrompt.swift
xcrun swiftc "${FLAGS[@]}" -lZptahWire -lZptahUI -lZptahGroup -o wire-fixture-tests "$IOS/Tests/WireFixtures/main.swift" QuestionPrompt.swift
./wire-fixture-tests "$IOS/Tests/WireFixtures/samples"
