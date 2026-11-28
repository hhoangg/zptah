# Cloud development flow - research and design

Status: spec for review. Only topic 3 (manual macOS CI) is approved and implemented, in its own
PR (`ci/native-macos-dispatch`). The other topics wait for the owner's answers to "Open
questions". Source: research session 2026-11-29. Line references are to `main` at 35b2272c.

## Problem

Developing zptah on the maintainer's Mac is too heavy. One worktree's
`crates/monocode-gpui/target` grows to 80-200 GiB, the large GPUI test binary is relinked on
every `cargo test`, many agent sessions run in parallel, and the SSD wears. Measured on the main
checkout on 2026-11-29: `target/native-dev` is 46 GiB, of which `incremental` is 37 GiB and
`deps` 8.4 GiB. The goal is to run development in cloud sandboxes and keep the Mac for looking at
the app.

## Decisions from the owner (2026-11-29)

1. No macOS job runs automatically on GitHub Actions. That is deliberate: GitHub often had no
   macOS machine for this repo.
2. A dispatch-only macOS workflow is acceptable. The owner runs it on `main` before a release, and
   failures go to a session to fix.
3. The release must have a green macOS run for the release commit. There is no override.

## Topic 1: build cache for cloud sandboxes

### What the numbers say

Measured in Docker sandboxes (`docs/native/sandbox-build-box.md`, table at l.73-81):

| Step | Time |
|---|---|
| Cold setup, large sandbox (8 vCPU / 16 GB): clippy 193 s plus test build 565 s | 14 min 8 s |
| Cold setup, small sandbox (2 vCPU / 4 GB) | about 29 min |
| Edit loop, `check.sh --filter`: fmt 16 s, clippy 75 s, filtered tests 357 s | 8 min 18 s |
| Saving a template of a warm box / creating a sandbox from it | about 2 min / 47 s |

CI on Linux, with a warm `Swatinem/rust-cache` restore on a 4-core runner: "GPUI test build"
takes 3-5 min. The compressed cache entry is only about 750 MB.

The edit loop is dominated by one `rustc` process for the `monocode_gpui` test binary (315-380 s,
peak memory about 7.6 GB). It recompiles the whole crate because the devcontainer sets
`CARGO_INCREMENTAL=0` (`.devcontainer/devcontainer.json`). On the Mac, where incremental is on,
the same step after a one-file edit took about 17 s instead of about 3 min
(`crates/monocode-gpui/Cargo.toml`, `[profile.native-dev]` comment).

### sccache with Cloudflare R2

Configuration uses the S3 backend
(https://github.com/mozilla/sccache/blob/main/docs/S3.md, checked 2026-11-29; latest release
v0.20.1):

```
RUSTC_WRAPPER=sccache
SCCACHE_BUCKET=<bucket>
SCCACHE_ENDPOINT=https://<ACCOUNT_ID>.r2.cloudflarestorage.com
SCCACHE_REGION=auto
SCCACHE_S3_KEY_PREFIX=zptah/<target-triple>
SCCACHE_S3_RW_MODE=READ_WRITE     # READ_ONLY for untrusted contexts
SCCACHE_BASEDIRS=/workspaces       # strip the checkout path from cache keys
AWS_ACCESS_KEY_ID / AWS_SECRET_ACCESS_KEY  # injected, never in the repo
```

What is and is not cached for Rust
(https://github.com/mozilla/sccache/blob/main/docs/Rust.md):

- Cached: `rlib`/`lib` crates, which covers most of the 925 crates in
  `crates/monocode-gpui/Cargo.lock`.
- Not cached:
  - crates that invoke the linker (`bin`, `dylib`, `cdylib`, `proc-macro`);
  - build script compilation and execution;
  - linking;
  - incremental compilation (sccache refuses `CARGO_INCREMENTAL=1` unless
    `SCCACHE_ALLOW_INCREMENTAL` is set).
- The key includes the rustc version, the flags and the paths. `SCCACHE_BASEDIRS` makes
  different checkout paths hit.

Secrets:

- R2 API tokens can be scoped to one bucket, as "Object Read only" or "Object Read & Write"
  (https://developers.cloudflare.com/r2/api/tokens/).
- Trusted sandboxes get the read-write token. Anything that runs code from a fork PR gets
  read-only, or nothing.
- The app injects the token as sandbox environment through its existing secret path. It never
  goes into `devcontainer.json`, the repo or a log.
- Leave `SCCACHE_LOG` unset. The docs do not say whether debug logs could print request
  details.

Cost (https://developers.cloudflare.com/r2/pricing/):

- Storage is $0.015 per GB-month after the free 10 GB, and egress is free.
- Add a lifecycle rule that expires objects after 14-30 days
  (https://developers.cloudflare.com/r2/buckets/object-lifecycles/).
- Expected size is about 10-20 GB per target triple, so a few cents to a few dimes a month.

Expected effect:

- sccache only shortens the cold part: the dependency rlibs, which are most of the 14 min cold
  build.
- It does nothing for the edit loop. The `monocode-gpui` crate changes on every edit, and its
  test binary is a link step.
- Hit rate for dependencies should be high when the rustc version and flags match. This is not
  measured.

### Warm snapshot

For Docker sandboxes the warm snapshot already exists as a feature of `sbx`: a template saved from
a warm box.

- Saving takes about 2 min. Creating a sandbox from the template takes 47 s, against a 14 min
  cold setup.
- The template is not a running sandbox, so it does not bill compute.
- It covers everything sccache cannot: proc-macros, build scripts, the workspace crates, and the
  incremental data if the box was built with incremental on.
- It goes stale when `main` moves. A sandbox created from a template on an older `main` only
  rebuilds what changed (the doc measured a refresh 4 commits behind at 6 min 42 s).

For Codespaces the equivalent is a prebuild
(https://docs.github.com/en/codespaces/prebuilding-your-codespaces/about-github-codespaces-prebuilds):

- `onCreateCommand` (or `updateContentCommand`) builds, and the result is snapshotted per
  branch and devcontainer config. `postCreateCommand` is not part of the prebuild.
- Storage is billed like codespace storage ($0.07/GB-month), plus the Actions minutes of the
  prebuild.

### Recommendation

1. **Edit loop first: turn incremental on in long-lived dev sandboxes.** A dev sandbox lives for
   a ticket, so it is like the Mac, not like CI.
   - Keep `CARGO_INCREMENTAL=0` for one-shot builds (CI, `check.sh --full`).
   - Set it to 1 for the interactive session, for example in the session environment rather than
     `containerEnv`.
   - This is the only change that attacks the 6-8 min loop. The disk cost lands on the cloud
     disk, not the Mac. Needs one measurement in a large sandbox.
2. **Cold start: a warm template from `main`.**
   - The app (or a Mono habit) refreshes the project's template when `main` has moved and no
     refresh ran for N hours.
   - New sandboxes start from it.
   - This needs a "warm template" setting per project and a refresh action that reuses
     `scripts/sandbox/warm.sh`.
3. **sccache with R2: not needed at first.**
   - Add it only if the measurements show frequent cold builds that the template does not cover
     (Cargo.lock churn on branches, Codespaces without prebuilds), or to speed up CI.
   - If added, use the configuration above, behind an opt-in project setting.

This reverses the first answer in the session ("sccache first"). The sandbox measurements show
the cost is in the edit loop and the workspace crate, which sccache cannot cache.

## Topic 2: choosing services when a cloud session starts

A general feature for any repository, not specific to zptah. zptah's own devcontainer is
single-container (`build.dockerfile`, features `node` and `sshd`), so it has nothing to toggle.

### What exists

- **Devcontainer read before start.** `project_cloud::devcontainer_info`
  (`crates/monocode-core/src/cloud_sessions/project_cloud.rs:326`) parses the local devcontainer
  JSONC, but reads only `hostRequirements` and the sshd feature.
- **Docker sandboxes** run `devcontainer up --workspace-folder ... [--config ...]` inside the
  sandbox (`crates/monocode-core/src/cloud_sessions/backend/docker_up.sh:49`, lifecycle commands
  at l.90). The Dev Container CLI is installed by `docker_provision.sh`.
- **One container assumed.** `ContainerInfo` (`cloud_sessions/docker_start.rs:174`) holds a
  single container. That is fine for compose: the CLI attaches to `service`.
- **Codespaces** are created through `POST repos/{repo}/codespaces` with an optional
  `devcontainer_path` (`crates/monocode-core/src/codespaces.rs`, `create_started`). That API has
  no services parameter.
- **`sessions.start`** accepts `target: {kind, instance, kit, ...options}`. The options are
  per backend, and only allowed with `instance: "new"`:
  - sandbox: `branch, cpus, memory, ttl, template, image`
    (`mono/cloud_api/sandbox_provider.rs:39`);
  - codespace: `branch, machine` (`mono/cloud_api/codespace_provider.rs:54`).
  - Other lists of target keys exist and must stay consistent: the mobile/web policy
    (`mobile/cloud_policy.rs:492`) and workflow templates (`mono/workflows/model.rs:616`).
- **UI.** The composer's RUN ON CLOUD rows (`CloudRow` in
  `crates/monocode-gpui/src/conversation/cloud_target.rs`) already carry per-session overrides
  such as size, branch and runtime.

### What is missing

- No parsing of `dockerComposeFile`, `service` or `runServices`, and no reading of the compose
  files' `services:`.
- No place to store the selection: not in `DockerProjectConfig`, `CloudCreate`, the start
  request or the `devcontainer up` call.
- No "Services" row in the UI, no `services` start option, and nothing about it in the Mono
  docs (`mono/bridge.rs:26-41`).
- No Codespaces mechanism. The platform cannot pick services.

### Spec semantics (https://containers.dev/implementors/json_reference/)

- `dockerComposeFile` is a path or an ordered list of paths, relative to `devcontainer.json`.
- `service` is the container the tool attaches to.
- `runServices` lists the services to start. When it is unset, all services start.
- `shutdownAction` defaults to `stopCompose` for compose.
- The Dev Container CLI has no `runServices` flag. It has `--override-config <path>` on `up`
  and `run-user-commands`
  (https://github.com/devcontainers/cli, `src/spec-node/devContainersSpecCLI.ts`).

### Design

1. **Detect.** Extend `devcontainer_info` with a `compose` part:
   - the compose file paths;
   - the attached `service`;
   - the declared `runServices`;
   - the service names, from the top-level `services:` keys of each compose file, merged in
     order.

   A single-container config (`image` or `build`) gets `compose: None`, and the UI shows no
   services row. Compose features the parser does not handle (`include`, `extends`, env
   interpolation in names) make the list "unknown": the row says "All services" and offers no
   toggles, which keeps today's behavior. The list is read from the local checkout, so the
   target branch can differ. The row notes the branch it was read from.
2. **Choose.**
   - Add a "Services" row to the RUN ON CLOUD section for a new sandbox, with one toggle per
     service.
   - Default: the declared `runServices`, or all services when it is unset.
   - The attached `service` is always on and cannot be toggled. Services it `depends_on` are
     shown as "started by X", because compose starts dependencies anyway (to verify with the
     CLI).
   - The project settings store a default (`services: Option<Vec<String>>`, `None` = the
     config's own default). The row overrides it per session.
3. **Apply (Docker sandbox).**
   - Write an override devcontainer config into a temp path in the sandbox: the original config
     with `runServices` replaced and compose paths made absolute.
   - Pass it with `--override-config` to both `devcontainer up` and `run-user-commands`.
   - Phase 0 is a spike that checks whether the CLI merges the override or replaces the config,
     and whether compose paths resolve.
4. **Codespaces.** Not supported: the API has no parameter, and the compose stack runs outside
   the dev container.
   - The row shows "All services (Codespaces starts every service in `runServices`)".
   - A `services` option in `sessions.start` with `kind: "codespace"` is refused with that
     message.
   - Repositories that need variants can ship `.devcontainer/<name>/devcontainer.json`
     configs, which the existing devcontainer-path setting already picks.
5. **Monos.**
   - `sessions.start` gets `target.services: ["web", "db"]`, allowed only for
     `kind: "sandbox"` and `instance: "new"`.
   - Validation: every name must be a known service when the list is known, and the attached
     `service` is always added.
   - `"services": "all"` means the config's default.
   - The bridge docs and the mobile/workflow key lists are updated together.
   - `sessions.moveToCloud` is out of scope: a moved session uses the project's saved default.
6. **Tests.**
   - Parser: single file, list of files, `runServices` set and unset, unknown constructs.
   - Validation: unknown service, codespace refused, `instance` not new.
   - Override file content.
   - GPUI: row hidden for single-container configs, defaults, the attached service locked.

## Topic 3: macOS CI

### Why GitHub's macOS jobs were not acquired

Monoptah (public, standard `macos-latest` label, so not a billing problem):

- On 2026-11-04, seven pushes within about an hour each started 3 macOS jobs. That is about 20
  jobs against GitHub's limit of 5 concurrent macOS jobs on Free, Pro and Team
  (https://docs.github.com/en/actions/reference/limits).
- They sat queued 20-40 min and were cancelled.
- In the same weeks GitHub retired `macos-14`, with brownouts up to 2026-10-30, and warned
  about capacity
  (https://github.blog/changelog/2026-10-01-github-actions-macos-14-runner-image-retirement).

When jobs did run (2026-10-20 to 11-07): the GPUI macOS job averaged 27 min (max 34, 9 runs),
core on macOS 6 min, and the macOS package 12 min.

### Alternatives (checked 2026-11-29)

| Option | macOS arm64 | Free / OSS | Price | Notes |
|---|---|---|---|---|
| GitHub-hosted `macos-latest` | M1, 3 vCPU, 7 GB, 14 GB SSD | Free and unlimited on public repos | - | 5 concurrent macOS jobs; queues under load |
| Blacksmith | M4, 6 or 12 vCPU | Free tier 3,000 x64 min, about 150 macOS min | $0.08/min | Change the `runs-on` label; 150 GB disk (https://docs.blacksmith.sh, https://www.blacksmith.sh/pricing) |
| Namespace | M4 Pro / M5 shapes | $0 developer plan, pay as you go | $0.06-0.09/min (6 vCPU) | 12 macOS vCPU concurrent on the developer plan (https://namespace.so/pricing) |
| WarpBuild | M4 Pro, 6x/12x | None | $0.08 / $0.16 per min | 120 GB disk (https://www.warpbuild.com/pricing) |
| Depot | M4 / M2 | Not seen | $0.08/min | Capacity "not fully elastic" (https://depot.dev/docs/github-actions/runner-types) |
| Cirrus Runners / Cirrus CI | - | - | - | Cirrus Labs joined OpenAI on 2026-04-07; Cirrus CI shut down 2026-06-01; Runners closed to new customers (https://cirruslabs.org/) |
| BuildJet | - | - | - | Shut down 2026-03-31, never offered macOS (secondary source) |
| MacStadium FOSS program | Mac mini | Free if accepted | - | Requires a free project at least 3 months old with no commercial funding; zptah was created 2026-11-24 (https://www.macstadium.com/company/opensource, unverified details) |
| AWS EC2 Mac | M1 to M4 metal | No | About $1.23/h (`mac-m4.metal`, secondary source) | 24 h minimum dedicated host |
| Scaleway Apple silicon | M1/M2/M4 | No | About EUR 149/month (M4-S) | 24 h minimum |
| Own Mac mini + Tart VMs | Yes | Free; Tart is `openai/tart` under FSL-1.1-ALv2, no fees | Hardware | Self-hosted on a public repo: never run fork PRs; dispatch or push to main only; a fresh VM per job |

GitHub warns that self-hosted runners should almost never be used on public repositories
(https://docs.github.com/en/actions/security-for-github-actions/security-guides/security-hardening-for-github-actions).
A runner on the maintainer's own development Mac would also bring back the load this spec
removes.

### Decision (implemented in PR `ci/native-macos-dispatch`)

- **Workflow.** `.github/workflows/native-macos.yml` is `workflow_dispatch` only, `permissions:
  contents: read`, with a per-ref concurrency group.
- **Job.** One `macos-latest` job with a timeout runs `npm run native:check`.
  - Only one or two macOS jobs ever run, which is far under the limit of 5.
  - Dispatch needs write access, so fork PRs cannot start it.
- **Release gate.** `npm run native:release:mac` requires a successful run of it for the release
  commit.
  - It reuses a green run, and dispatches one when none exists.
  - The local build and package run in parallel with it.
  - It waits before tagging, and nothing is tagged on failure.
  - The local `native:check` and its stamp are removed.
- **What stays on the Mac.** Building, signing (the certificate lives only on the Mac) and
  packaging.
- **Fallback.** Blacksmith or Namespace pay-as-you-go via a label change if GitHub capacity
  keeps blocking releases. A Mac mini with Tart if one becomes available.

Risk: rare runs mean a mostly cold macOS `rust-cache` (entries unused for 7 days are evicted),
so a run may take longer than 27 min.

## Topic 4: seeing the native app when development runs in the cloud

The cloud sandboxes run Linux. The owner looks at the macOS app.

1. **Now: one preview worktree on the Mac.**
   - Keep one dedicated preview worktree (plus `release-main`), check out the branch or PR there,
     and run `npm run native:dev -- --detach`.
   - Each new branch rebuilds only what changed: incremental, no tests, no clippy.
   - The Mac then holds one or two target dirs instead of one per session. That alone removes
     most of the 80-200 GiB-per-worktree problem. Prune its `incremental` with
     `npm run worktrees:clean -- --prune-target` when it grows.
2. **Later: a CI-built dev app.**
   - `native-macos.yml` gets an input `app: true` that also builds and uploads a `zptah Dev.app`
     artifact.
   - The app offers "Install preview build" (download with `gh run download`, install into
     `~/Applications`).
   - Limit: CI signs ad hoc, because the stable signing certificate lives only on the Mac. macOS
     permission grants (Full Disk Access and similar) will not carry over, and Gatekeeper
     quarantine must be cleared. It is fine for looking at UI, not for testing permissions.
3. **Not pursued:** Linux screenshots from the sandbox. GPUI needs a display and a GPU stack
   there, and the result would not show the macOS rendering anyway.

## Open questions

1. Dev sandboxes: Docker Sandboxes (`sbx`), Codespaces, or both? The account limit of 4 sandboxes
   and 24 vCPU at once (`docs/native/sandbox-build-box.md`) caps parallel agent sessions; is
   that enough?
2. Monthly budget for cloud sandboxes, and for a paid macOS runner if GitHub keeps blocking
   releases?
3. Is a spare Mac mini available for a Tart-based runner?
4. R2 for sccache, if it is ever added: the owner creates the bucket and the two scoped tokens.
5. Topic 1: approve measuring incremental-on plus a warm template before any sccache work?
6. Topic 2: approve the design, and the Codespaces limitation (no service selection there)?
