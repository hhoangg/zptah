#!/usr/bin/env bash
# Runs ios/core against a real Worker (wrangler dev, local storage) and a real zptah desktop without a display, on
# Linux: a Docker Sandbox, never the Mac. Needs cargo, Node 22.12 or newer and pnpm (or npx).
#
#   ios/scripts/test-live.sh [--fixtures DIR] [--verbose]
#
#   --fixtures DIR      writes the JSON the desktop sent, anonymised (ios/UI/Tests/ZptahUITests/Fixtures)
#   LIVE_SKIP_BUILD=1   use the desktop binaries that are already in crates/monocode-gpui/target/native-dev
#   LIVE_KEEP=1         keep the temp dir (Worker log, desktop data)
#
# Everything is made for the run and deleted after it: account, passkey, desktop, devices. It contacts localhost only;
# there is no option for another server.
set -euo pipefail
IOS=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
REPO=$(dirname "$IOS")
[ "$(uname -s)" = Linux ] || { echo "Run this in a Linux sandbox (see ios/README.md)." >&2; exit 2; }

if [ "${LIVE_SKIP_BUILD:-}" != 1 ]; then
  cargo build --locked --profile native-dev --manifest-path "$REPO/crates/monocode-gpui/Cargo.toml" \
    -p monocode-core -p monocode-gpui --bins
fi
cargo build --locked --manifest-path "$IOS/core/Cargo.toml" --example live_client
if [ ! -x "$REPO/web/e2e/node_modules/.bin/wrangler" ]; then
  pnpm=(pnpm); command -v pnpm >/dev/null || pnpm=(npx -y pnpm@12.21.0)
  (cd "$REPO/web" && "${pnpm[@]}" install --frozen-lockfile --filter @monoptah/e2e... --filter @monoptah/worker...)
fi
exec node --experimental-strip-types --experimental-sqlite --disable-warning=ExperimentalWarning "$IOS/scripts/live/run.mjs" "$@"
