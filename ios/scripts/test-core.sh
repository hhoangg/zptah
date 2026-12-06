#!/usr/bin/env bash
# The Linux-runnable checks of the Rust core (what CI runs): fmt, clippy -D warnings, tests.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../core"
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
