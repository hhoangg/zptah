#!/bin/sh
# RUSTC_WRAPPER for the macOS check in .github/workflows/native-macos.yml.
#
# Only dependencies from outside the checkout go through sccache. The workspace
# crates change on every commit, so caching them would only fill the bucket. Two
# rules send a crate straight to the compiler:
#
# 1. Cargo sets CARGO_PRIMARY_PACKAGE for the rustc invocations of the packages the
#    user selected on the command line (-p, or the workspace defaults) and never
#    for their dependencies (see "Environment variables Cargo sets for crates" in
#    the Cargo reference). cargo clippy passes clippy-driver as
#    RUSTC_WORKSPACE_WRAPPER for the workspace crates; those run it directly.
# 2. CARGO_MANIFEST_DIR inside GITHUB_WORKSPACE: workspace and path crates that are
#    not primary (monocode-core when only monocode-gpui is selected, vendor/*,
#    crates/mobile-link). Without GITHUB_WORKSPACE only rule 1 applies.
#
# An sccache problem must not fail the build: without an sccache binary the
# compiler runs directly (SCCACHE_IGNORE_SERVER_IO_ERROR covers a server that
# cannot be reached).
#
# Cargo calls the wrapper as `wrapper rustc args...` (or `wrapper clippy-driver
# rustc args...`), so "$@" is the whole command line.
if [ -n "${CARGO_PRIMARY_PACKAGE:-}" ]; then
  exec "$@"
fi
if ! command -v sccache >/dev/null 2>&1; then
  exec "$@"
fi
if [ -n "${GITHUB_WORKSPACE:-}" ] && [ -n "${CARGO_MANIFEST_DIR:-}" ]; then
  workspace="${GITHUB_WORKSPACE%/}"
  # The trailing slash keeps /x/repo2 from matching /x/repo.
  case "${CARGO_MANIFEST_DIR%/}/" in
    "$workspace"/*) exec "$@" ;;
  esac
fi
exec sccache "$@"
