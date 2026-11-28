# zptah release flow

How `npm run native:release:mac -- X.Y.Z` and `.github/workflows/native-release-monoptah.yml`
fit together, what runs in parallel, and what to do when a step fails. The short version is in
"Releasing the native app" in `CLAUDE.md`.

## Timeline

```text
Mac (script)                                   CI (early run)
------------------------------------------     -----------------------------------------
preconditions, notes generated, toolchain
dispatch the early run  ------------------->   plan (commit from the sha input)
find, reuse or dispatch native-macos.yml       package linux, windows, rpm (about 20 min)
cargo build, package                           macOS check on macos-latest (native:check)
recheck HEAD and tree                          await-release: waits for the tag, the release
wait for native-macos.yml green for HEAD         and the 3 macOS files, then needs a green
wait for native.yml green for HEAD               native.yml run for the commit
tag, push the tag, gh release create  ----->   await-release sees them and plans again
watch that the run started                     publish: sign, verify, upload, feed
                                               homebrew: bump the cask
```

The script deletes the built `zptah.app` from `target/aarch64-apple-darwin/release`
once packaging ends (on success, on failure and in `--dry-run`), so Spotlight and Launchpad do not
list stale copies. Only the archives in the temp release dir are kept.

native.yml runs on the push of the last merge, in parallel with all of this. The script waits
for it, and for the macOS check, only right before it tags.

## The macOS check

`native-macos.yml` runs the full `npm run native:check` (native node tests, fmt, clippy
`-D warnings`, core and GPUI tests) on `macos-latest`. It starts on `workflow_dispatch` and
nightly (cron `0 19 * * *`, 02:00 UTC+7), never from a pull request or a push: a macOS job per
push once queued about 20 jobs against GitHub's limit of 5 concurrent macOS jobs. A cheap Linux
`Gate` job decides for the nightly run: it skips the macOS job when the ref is not main or when a
run of the workflow already passed its `macOS check` job for the same commit (a read error runs
the check); a dispatch always runs. A red main is therefore re-run every night until it is green,
with no new commit needed. That is by design.
Right after the preconditions the script lists the runs of that workflow for HEAD (dispatch or
nightly, on main). Because a nightly run whose macOS job was skipped still concludes `success`,
it accepts a run only when its `macOS check` job succeeded (`gh run view ID --json jobs`):

- a passed run is reused (its URL is logged), a queued or in progress run is reused and waited for;
- no run, or only failed or cancelled ones, means a new dispatch on main (HEAD is origin/main, and
  the script checks that again right before dispatching);
- `--recheck` dispatches a fresh run even when one passed, but never next to a running one, so two
  runs for one commit never race.

Right before tagging the script waits for that run (`--macos-timeout MINUTES`, default 120). A
run that stays queued with no job for 10 minutes is cancelled, confirmed and replaced (at most 2
replacements); a run whose job just waits for a runner is only reported. A failed, cancelled or
timed out run stops the script with nothing tagged. The macOS run is never cancelled by the
script on an unrelated failure: a running or green run is reused by the next attempt. If only a
flaky job failed, re-run the failed jobs on GitHub, then run the script again. Otherwise fix the
cause on main and run it again for the new commit. Building, signing and packaging stay on the
Mac.

`--local-check` is the escape hatch for when GitHub cannot provide a macOS runner. It runs
`npm run native:check` on the Mac, before the build, instead of the CI check: `native-macos.yml`
is not looked up, dispatched or waited for. The script prints a warning, adds the line "The macOS
check for this release ran on the maintainer's Mac (--local-check), not on CI." to the release
notes, and refuses `--recheck` and `--macos-timeout` with it. `--dry-run` runs the check too.
native.yml is still required.

### Optional sccache on Cloudflare R2

The macOS job can cache the compiled dependencies in an R2 bucket with sccache. It is optional:
the job enables it only on main (nightly and dispatch) and only when all four repository secrets
exist; otherwise it runs exactly as without it (the rust-cache of the target directory stays).

- Secrets: `SCCACHE_R2_ACCESS_KEY_ID`, `SCCACHE_R2_SECRET_ACCESS_KEY`, `SCCACHE_R2_ENDPOINT`
  (`https://<account>.r2.cloudflarestorage.com`) and `SCCACHE_R2_BUCKET`. The workflow masks the
  endpoint, its host and the bucket and never prints a secret. The step "Start sccache" is the only
  one that carries the credentials (plus the size report step); it starts the sccache server, which
  keeps them, and nothing is written to `GITHUB_ENV` except `RUSTC_WRAPPER` and
  `SCCACHE_IGNORE_SERVER_IO_ERROR=1`. The sccache docs do not say outright that the client needs no
  storage settings once the server runs; this rests on the server being the process that talks to
  storage and reading its settings at start. If sccache cannot start, the job continues without it.
- Repo secrets are readable by any workflow run started by someone with write access, including a
  dispatch on a branch that edits the workflow. That is accepted because only maintainers have
  write access, and the workflow wires the secrets on main only.
- Dependencies only: `scripts/ci/sccache-deps-only.sh` is the `RUSTC_WRAPPER`. Cargo sets
  `CARGO_PRIMARY_PACKAGE` for the packages selected on the command line and not for their
  dependencies, and the wrapper also compiles anything under `GITHUB_WORKSPACE` (path crates,
  `vendor/`) directly, because those change with the commit. sccache only caches rustc runs that
  emit `link`, never bin, dylib, cdylib or proc-macro crates, build scripts, linking or incremental
  builds, so the clippy pass over dependencies is not cached and the test build is.
  `SCCACHE_IGNORE_SERVER_IO_ERROR=1` makes an unreachable sccache server fall back to the local
  compiler. A storage read error is treated by sccache as a miss (not verified in its docs).
- Keys live under the prefix `macos-arm64/native-dev` (one prefix per platform and profile).
- Owner setup in Cloudflare (free tier: 10 GB-month Standard storage, 1M Class A and 10M Class B
  operations, free egress; sccache never evicts from S3 or R2, so the bucket needs a lifecycle):
  1. Create a bucket and a bucket-scoped API token with "Object Read & Write"; its Access Key ID,
     Secret Access Key and the account endpoint are the secrets above.
  2. Add a lifecycle rule that deletes objects older than 14 days. Dashboard: R2 object storage,
     Overview, the bucket, Settings, Object Lifecycle Rules, Add rule, Save changes. Or with
     wrangler (https://developers.cloudflare.com/workers/wrangler/commands/r2/):
     `npx wrangler r2 bucket lifecycle add <BUCKET> [NAME] [PREFIX] --expire-days N`, for example
     `npx wrangler r2 bucket lifecycle add <BUCKET> expire-14d --expire-days 14` (no prefix means
     the whole bucket). The docs do not say whether the age counts from upload or last access; it
     reads as upload, so an object still in use is re-uploaded after it expires (at worst one cold
     miss per object every 14 days).
- Measuring: after `native:check` the job prints `sccache --show-stats` and writes the object
  count and total size of the prefix and of the whole bucket (summary lines only, never keys) and
  `df -h /` before and after (the runner SSD is about 14 GB) to the step summary. If the cache
  does not fit in 10 GB, drop sccache.
- First cold run: `gh workflow run native-macos.yml --repo hhoangg/zptah --ref main`, then
  `gh run watch` and open the run summary. Read the duration of each step (the build under
  `npm run native:check` dominates), the sccache hit and miss counts, the R2 size lines and the
  two disk lines.
- A second run measures rust-cache, not sccache: after the first main run rust-cache restores the
  compiled dependencies, so sccache only matters when the rust-cache key misses (a `Cargo.lock` or
  toolchain change). To measure a warm sccache run on main, skip rust-cache (the nightly run always
  uses it): `gh workflow run native-macos.yml --repo hhoangg/zptah --ref main -f rust_cache=false`.

## Release notes

Generated by `scripts/native-release-notes.mjs` before the long checks, so a problem stops the
script early.

- Start: the highest plain `native-vA.B.C` tag that is an ancestor of HEAD and lower than the
  version (pre-release tags are ignored), or `--since REF`. No such tag is an error asking for
  `--since REF`.
- Commits: `git log --first-parent -z` since then (NUL-separated, so no commit text can break
  the parse). The PR number comes from a squash subject
  `title (#N)` or a merge subject `Merge pull request #N from ...`. The title and labels come
  from `gh api repos/hhoangg/zptah/pulls/N`. There is no fallback to the commit subject (a
  squash subject can be edited at merge time, a merge subject has no title), so a gh failure
  is an error. A commit without a PR number uses its subject and has no number.
- Sections by the Conventional Commits type of the title: Breaking changes (a `!` in the
  title, or a `BREAKING CHANGE:` or `BREAKING-CHANGE:` footer in the commit body), Features,
  Fixes, Performance, Reverts. `docs`, `chore`, `ci`, `test`, `build` and `refactor` are skipped
  unless the PR has the label `user-visible`; then they are listed under "Other changes", the
  same section that holds titles that do not parse or have an unknown type (those are never
  dropped). A PR number that appears twice is listed once.
- The label `user-visible` must exist in the repository for it to be used on a PR. It does not
  exist yet; create it before relying on it (for example `gh label create user-visible`).
- Upstream syncs: a merge PR from `hardbeat920/monocode` has a `chore` title, so it is skipped
  and the upstream user-visible changes it brings are not listed. Describe them in the
  highlights (`--notes FILE` or the docs file), or put the `user-visible` label on the sync PR
  to list the PR title itself.
- Highlights (optional): `--notes FILE`, otherwise `docs/native/monoptah-release-notes.md` when
  its first line is exactly `# zptah X.Y.Z` for this version. A file for another
  version is ignored (the script says so).
- The notes are written to `release-notes.md` in the temp release dir, used for
  `gh release create --notes-file`, and printed. The publish job reads the release body back
  and signs the feed with exactly that text. `checkNotes` still requires the body to start with
  the version heading. If the release body is emptied or its first line is edited afterwards,
  `publish` fails at `checkNotes` before anything is published. Restore the body (first line
  `# zptah X.Y.Z`) with `gh release edit native-vX.Y.Z --notes-file FILE`, then re-run
  the failed jobs.

## The early run and await-release

The workflow has two modes.

- Early run: inputs `tag`, `sha` (full 40 hex) and `request_id` (only in the run name, so the
  script can find its run). The tag and the release may not exist yet. `plan` builds the commit
  and leaves macOS out of the matrix (`plan --defer-macos`). `await-release` polls every 30
  seconds, up to 120 minutes, until the tag exists and points at the sha (another commit fails
  at once), the release exists (only HTTP 404 means absent) and has all three macOS files in
  state `uploaded` (a partial set is waited for). Then it requires a successful native.yml push
  run on main for the sha (see "The native.yml check" below), plans again with the published
  files and fails if that plan builds different platforms than the first one. `publish` needs it, checks that the tag is the built
  commit before signing, and takes the reuse list from it.
- Tag only (`gh workflow run native-release-monoptah.yml --ref main -f tag=native-vX.Y.Z`): the
  old path. The tag and the release with the macOS files must exist, and native.yml must be
  green for the tag's commit (the same check). Use it to start a release again after the early
  run is gone.

The native.yml check: `node scripts/native-release-monoptah.mjs ci-gate <sha>` (plan in tag-only
mode, await-release in the early run) reads the unfiltered list of native.yml push runs on main
for the sha and judges each run's `conclusion`. It retries up to 6 reads, 20 seconds apart (about
2 minutes), while no successful run is visible yet; it fails at once when every run finished
without success. The `status=success` filter is not used: GitHub's filtered index can miss
successful runs for hours. A list with fewer runs than its total and no successful run in it is
treated as a read error. The runs API returns the latest attempt of each run, so a rerun that
failed after an earlier success reads as a failure, and a rerun still in progress reads as
pending: wait for it to finish, then dispatch again.

Tools versus the built commit: the helper scripts (`native-release-monoptah.mjs`,
`package-native-monoptah.mjs`) used by `plan`, `await-release` and `publish` come from a second
checkout (`release-tools/`) of the ref the workflow was dispatched on, not from the commit being
released. So the tag-only dispatch also works for a tag cut before those scripts gained
`--defer-macos`, `--check-planned` or `macos-ready` (for example `native-v0.53.4`). The "Test
the release scripts" step tests these tools. Building and packaging still use the planned
commit. Every call of a helper checks its exit status, and the polling reads of the wait loop
are retried 3 times, 10 seconds apart (an HTTP 404 for the release is an answer, not an error).

## Updater key, feed and cask

- The updater signing key is at `~/.config/zptah/updater.key` (password in
  `~/.config/zptah/updater.key.password`), never in the repo. Its public half, minisign key id
  `437A3F6DE4A767DD`, is `assets/native/updater.pub`; the workflow and the local script read that
  file, so there is one copy.
- The repository secrets on `hhoangg/zptah` are `UPDATER_SIGNING_KEY` and
  `UPDATER_SIGNING_KEY_PASSWORD`. Only the `publish` job reads them, and maps them to
  `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` for the signer. The local
  script removes both name families from the environment of every child process.
- The feed compiled into the app is
  `https://github.com/hhoangg/zptah/releases/download/native-latest/latest.json`.
- The cask is `Casks/zptah.rb` in the tap `hhoangg/homebrew-zptah`. The `homebrew` job only bumps
  `version` and `sha256`, so push `packaging/homebrew/zptah.rb` to the tap as `Casks/zptah.rb`
  once, by hand, before the first release. The job needs the `HOMEBREW_TAP_TOKEN` secret.

## The first zptah release

- Run the script from a clone whose `origin` is `hhoangg/zptah` (https or ssh). The script
  refuses any other origin before it tags or pushes, because tags and pushes go to
  `origin` while the release goes to `hhoangg/zptah`.
- Local tags from the Monoptah repository (`native-v*`, `host-v*`) must not be present, or the
  notes pick the wrong previous tag and a leftover `native-vX.Y.Z` blocks that version. Check
  with `git tag --list 'native-v*'` and delete them locally (`git tag -d`); never push a mirror of them.
- With no earlier `native-v*` tag the notes have no starting point: pass `--since <first commit>`
  (for example the root commit of the repository) and, for hand-written highlights, `--notes FILE`.

## Concurrency and timeouts

Runs of one tag share the group `native-monoptah-release-<tag>` (nothing is cancelled). GitHub
allows one running and one pending run per group, and a newer pending run replaces an older
pending one, so repeated dispatches of one tag collapse to one waiting run. The `publish` job
also holds the group `native-monoptah-publish`, so feed writes of different tags never overlap;
if three publish jobs queue at once, the middle one is cancelled and its tag is released again
with the tag-only dispatch. `homebrew` keeps the `homebrew-tap` group. Every job has a
`timeout-minutes`.

A duplicate run is harmless: it plans against the release, finds everything published, builds
nothing, uploads nothing (published assets are never replaced) and republishes the same feed
version (a feed never goes back to an older version).

## When something fails

| Where it stops | What is left | What to do |
|---|---|---|
| Precondition, notes, toolchain check | Nothing | Fix what the message says, run the script again. |
| macOS check red, cancelled or timed out, build, package, HEAD moved, tree dirty, CI red, CI wait timeout | Nothing is tagged. The script cancels the early run and says so; if the cancel fails it prints `gh run cancel ID --repo hhoangg/zptah`. A macOS check run is left as it is | Fix it on main and run the script again. After a timeout, run it again when the run or CI is done (a running or green macOS run is reused). `--ci-timeout MINUTES` and `--macos-timeout MINUTES` wait longer. |
| `git tag` | Nothing was pushed; early run cancelled | Check git status, run the script again. |
| `git push` of the tag | The tag may be on origin | If not, `git tag -d` and run again (cancel the early run first). If it is, create the release by hand with the printed command; the early run keeps waiting up to 120 minutes and continues by itself. |
| `gh release create` | Tag on origin, release missing or partial | Create the release or upload the missing files (never replace an uploaded file). The early run continues. |
| Dispatch after the release | Tag and release exist, no running workflow | `gh workflow run native-release-monoptah.yml --repo hhoangg/zptah --ref main -f tag=native-vX.Y.Z` (safe to repeat). |
| A CI package job fails | Release holds only the macOS files | Re-run the failed jobs, or dispatch with the tag only. Nothing more is published until all platforms are in. |
| Ctrl-C or SIGTERM while the script waits (CI wait, run watching) | Before the tag the early run is cancelled and "Nothing was tagged" is printed; after the push the recovery is printed. Exit 130 | Run the script again (before the tag) or follow the printed commands. |
| Ctrl-C between two child processes | Nothing is cleaned up | Before the tag: the early run fails by itself at its 120 minute wait and nothing is published; cancel it to save the minutes. After the tag: check `gh release view native-vX.Y.Z` and continue as above. |
| `plan` or `await-release` fails with "The native.yml check ... failed" while native.yml is green (or a rerun of it has finished) | Nothing published | Dispatch again: `gh workflow run native-release-monoptah.yml --ref main -f tag=native-vX.Y.Z` (safe to repeat). |
| A platform has only some of its files published | The plan job fails | Delete that platform's published assets (files and `.sig`) by hand, then re-run. |

Never re-run `native:release:mac` for an existing tag: it refuses.

## Stuck runs

A run that GitHub leaves `queued` with no job for more than 10 minutes is stuck (a run
`pending` behind its tag's group is only waiting and is not touched).

- The early run is also checked for health (`gh api .../actions/runs/ID/jobs`) after
  the macOS run was found or dispatched, after the build, after the CI wait and once the release exists. A job that
  failed, was cancelled or timed out (even while the run still shows in progress, because
  await-release keeps waiting), or an await-release job that is no longer queued or running,
  loses the run (a successful await-release is healthy). Before the tag a stuck run is cancelled, confirmed and replaced by a new early
  run, and a lost run is cancelled and a fresh run follows the release. After the release a lost
  run is cancelled, the cancel is confirmed, and only then a new run is dispatched (at most 2
  replacements in total); an unconfirmed cancel dispatches nothing and prints the commands. If the run or its jobs cannot be read after 3 tries, the run is kept and the
  script warns "Could not verify the CI run; watch it: URL", again at the end.
- After the release: the script polls the run every 30 seconds for up to 15 minutes until it has
  a job or is in progress. A stuck run is cancelled, confirmed with `gh run view --json status`
  and only then replaced by a fresh dispatch, at most 2 times. If the cancel cannot be
  confirmed, no new run is dispatched (two runs must not race) and the script prints the
  `gh run cancel` and manual dispatch commands. After 2 replacements that are stuck too it
  stops and points at https://www.githubstatus.com.

## Stable signing identity

macOS releases are signed with a stable self-signed certificate (CN "Monoptah Native Release
Signing"), not ad-hoc. An ad-hoc signature has a cdhash-based designated requirement (DR), so
every update looked like a new app to macOS TCC and dropped grants such as Full Disk Access.
With the certificate the DR is `identifier "app.zptah.desktop" and certificate leaf = H"<sha1>"`
and stays the same across rebuilds, so grants survive updates. The certificate is not trusted
and does not need to be: `codesign` signs with it anyway (`security find-identity` shows it as
`CSSMERR_TP_NOT_TRUSTED`). The app is still not notarized. Signing uses the hardened runtime (`--options runtime`) with
`assets/native/Entitlements.plist` (`allow-jit` and `allow-unsigned-executable-memory` only) and no
timestamp, because a self-signed certificate has no timestamp authority. The runtime flag does not
change the designated requirement. Entitlements audit: the app loads only system frameworks (no `dlopen`
of plugins or vendor dylibs, so no `disable-library-validation`), reads no `DYLD_*` variables (no
`allow-dyld-environment-variables`), and uses no microphone, camera, screen capture or Apple Events
target. It does use the Keychain through the `keyring` crate (the legacy login keychain, items trusted
by the designated requirement), which needs no entitlement. So no further entitlement or usage string
is needed. WKWebView runs its JIT work in system processes. Adding any of these later needs a new audit and an
update of `REQUIRED_ENTITLEMENTS` in `scripts/native-signing.mjs`.

The leaf SHA-1 is pinned in `crates/monocode-core/src/app_update/install.rs`
(`PINNED_LEAF_CERTIFICATE_SHA1`): the updater skips Gatekeeper only for a download that satisfies the pinned
requirement (or an ad-hoc app replacing an ad-hoc app). Re-creating the certificate therefore needs a release signed with the old
certificate that ships the new pin first.

### One-time setup (on the release Mac)

```bash
scripts/setup-native-signing-identity.sh
```

It creates a 20 year certificate with openssl, imports it into the login keychain with
`-T /usr/bin/codesign`, asks for a backup passphrase (typed, never echoed, logged or put on a command line), writes
the encrypted backup `~/monoptah-native-signing.p12` first (`--backup PATH` to change it; it refuses to
overwrite an existing file, use `--import` instead), then imports the key and certificate from a private
temp dir that is removed afterwards, sets the key partition list (asks for the keychain password, so
codesign never shows "Always Allow") and prints the SHA-1. Running it
again when the identity exists only prints the SHA-1. Then set, for example in your shell profile:

```bash
export MONOPTAH_NATIVE_SIGNING_IDENTITY=<SHA-1>   # the CN also works, the SHA-1 is preferred
```

Optional: `MONOPTAH_NATIVE_SIGNING_KEYCHAIN=/path/to/file.keychain-db` to sign from a specific
keychain (used for tests).

Store the `.p12` and its passphrase in a password manager. Never commit either (`*.p12` is
git-ignored), never paste the passphrase into a command line or a chat.

### Restoring on a new Mac

```bash
scripts/setup-native-signing-identity.sh --import /path/to/monoptah-native-signing.p12
```

Type the passphrase, then set `MONOPTAH_NATIVE_SIGNING_IDENTITY` to the printed SHA-1 (it is the
same SHA-1 as before, so the DR does not change).

### What the release does with it

The login keychain must be unlocked while the release signs (it normally is in a logged-in session;
an SSH or locked session makes codesign fail or prompt).

`native:release:mac` checks in its preflight (before anything is dispatched, also with
`--dry-run`, which signs too) that `MONOPTAH_NATIVE_SIGNING_IDENTITY` is set and listed by
`security find-identity -p codesigning`. `package-native-monoptah.mjs` then signs with
`MONOCODE_NATIVE_SIGNING_MODE=selfsigned`, runs `codesign --verify --deep --strict --verbose=2`,
prints `codesign -d -r-` and fails unless the code directory flags are `0x10000(runtime)`, the signed
entitlements are exactly `REQUIRED_ENTITLEMENTS` and the DR is exactly `identifier "app.zptah.desktop" and certificate leaf = H"<sha1 of the configured identity>"`
(no other hash, no extra clauses) and the signature is not ad-hoc. A common name that matches more than
one certificate is refused: use the SHA-1. There is no silent fallback to ad-hoc signing.

### First signed release: required highlight

The first release signed this way changes the DR once, so macOS asks users to grant again.
Pass this text as highlights with `--notes FILE` (first line `# zptah X.Y.Z`):

> After updating to this version, open System Settings > Privacy & Security > Full Disk Access,
> remove zptah and add it again one last time. Later updates keep the permission.

(Do not rely on `docs/native/monoptah-release-notes.md` for this: it is only used when its first
line names the exact version being released.)

### If the key is lost

Without the keychain item and the backup, a new certificate gets a new SHA-1, so the DR changes
once more and users must re-grant Full Disk Access again. Releases keep working; only the
permissions reset. Include the same highlight in that release.

## Dry run

`--dry-run` is optional. A real run is safe on its own because every check, including the wait
for native.yml, happens before the tag. The dry run exists to test changes to the script: it
runs the checks, the build and the package step (which signs, so it needs the
signing identity), prints the generated notes,
the files, the state of the macOS run (passed, running, missing or failed, with the dispatch
command it would run), the CI state (once) and the commands it would run. It never dispatches a
run, waits for CI, tags, pushes or publishes.
