// The pages beside chat, against the zptah app: files, changes, git, the vault, Monos, the Chief, sessions and the
// reads of the cloud. Git only talks to a bare repository made in the run's temp dir, the vault only gets made-up
// values, and nothing that costs money is called.
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** Every value given to the vault is one of these: no reply, sample or log may hold one. */
export const VAULT_VALUES = ["not-a-real-value-1", "not-a-real-value-2"];

export async function pageCases(ctx) {
  const { step, check, until, sleep, refused, samples, project, tmp, environment } = ctx;
  const phone = () => ctx.phone();
  const request = (method, params, id) => phone().request(method, params, id);
  /** What an app model reads of a refusal. */
  const failure = async (promise) => {
    const error = await refused(promise);
    return { code: error.code ?? null, message: error.message };
  };
  const git = (args, cwd = project) => {
    const run = spawnSync("git", args, { cwd, env: environment, encoding: "utf8" });
    if (run.status !== 0) throw new Error(`git ${args.join(" ")}: ${run.stderr}`);
    return run.stdout.trim();
  };
  const commits = (cwd = project, ref = "HEAD") => Number(git(["rev-list", "--count", ref], cwd));
  const write = (path, text) => {
    mkdirSync(join(project, path, ".."), { recursive: true });
    writeFileSync(join(project, path), text);
  };
  const projectId = (await request("workspace.list")).projects[0].id;
  const at = (fields = {}) => ({ projectId, ...fields });

  // --- Files ---

  const odd = ["docs/Tên có dấu & space #1.md", "docs/odd:12.txt", 'docs/quote " and \\ slash.txt', "-dash.txt"];
  git(["config", "user.name", "Example"]);
  git(["config", "user.email", "example@example.com"]);
  write("src/app.ts", 'export const greeting = "hello";\n// a comment\n');
  for (const path of odd) write(path, "odd name\n");
  write("notes.txt", "line one\r\nline two\r\n");
  write("src/windows.ts", "const one = 1;\r\nconst two = 2;\r\n");
  write(".env", "EXAMPLE_ONLY=not-a-secret\n");
  write("logo.bin", Buffer.from([0, 1, 2, 3, 0, 255]));
  write("large.txt", "0123456789abcdef\n".repeat(90_000)); // 1.5 MB: cut
  write("huge.txt", "0123456789abcdef\n".repeat(620_000)); // over 10 MB: not opened
  write("gone.txt", "soon gone\n");
  write("old-name.txt", "keeps its content when it is renamed\n".repeat(5));
  write(".gitignore", "ignored.log\nhuge.txt\n");
  write("ignored.log", "ignored\n");
  writeFileSync(join(tmp, "outside.txt"), "outside the project\n");
  symlinkSync(join(tmp, "outside.txt"), join(project, "way-out.txt"));
  git(["add", "-A"]);
  git(["commit", "-qm", "Files"]);

  await step("app: project.files lists folders and files, without .git and hidden files", async () => {
    const root = (samples.files = await request("project.files", at()));
    const names = root.entries.map((e) => e.name);
    check(names.includes("src") && names.includes("README.md"), `entries: ${names}`);
    check(!names.includes(".git") && !names.includes(".env"), `a hidden entry is listed: ${names}`);
    check(root.entries.find((e) => e.name === "ignored.log")?.ignored === true, "the ignored file is not marked");
    samples.filesFolder = await request("project.files", at({ path: "docs" }));
    check(samples.filesFolder.entries.length === 3, `docs: ${JSON.stringify(samples.filesFolder.entries)}`);
    samples.filesMissing = await failure(request("project.files", at({ path: "nowhere" })));
    samples.filesOutside = await failure(request("project.files", at({ path: ".." })));
    return `${names.length} entries; missing: ${samples.filesMissing.message}; "..": ${samples.filesOutside.message}`;
  });
  await step("app: project.search finds by name, never a hidden file", async () => {
    samples.search = await request("project.search", at({ query: "app" }));
    check(samples.search.results.some((r) => r.path === "src/app.ts"), JSON.stringify(samples.search));
    check((await request("project.search", at({ query: "env" }))).results.every((r) => r.path !== ".env"), ".env is found");
    check((await request("project.search", at({ query: "  " }))).results.length === 0, "an empty query finds something");
    check((await request("project.search", at({ query: "dấu" }))).results.some((r) => r.path === odd[0]), "the accented name is not found");
  });
  await step("app: project.file opens text with colours, odd names and CRLF", async () => {
    const file = (samples.file = await request("project.file", at({ path: "src/app.ts" })));
    check(file.text.startsWith("export const") && file.truncated === false && file.highlighted?.lines.length > 1, JSON.stringify(file).slice(0, 300));
    for (const path of odd) check((await request("project.file", at({ path }))).path === path, `${path} opened something else`);
    samples.fileCrlf = await request("project.file", at({ path: "notes.txt" }));
    samples.fileCrlfCode = await request("project.file", at({ path: "src/windows.ts" }));
    // A reference as a transcript writes it finds the file.
    check((await request("project.file", at({ path: "app.ts:2" }))).path === "src/app.ts", "a reference with a line is not resolved");
    const large = await request("project.file", at({ path: "large.txt" }));
    check(large.truncated === true && Buffer.byteLength(large.text) <= 1024 * 1024, `truncated ${large.truncated}`);
  });
  await step("app: project.file refuses hidden, too large, binary, outside and missing files", async () => {
    const cases = { fileHidden: ".env", fileHiddenMissing: ".env.local", fileTooLarge: "huge.txt", fileBinary: "logo.bin", fileOutside: "../outside.txt", fileSymlinkOutside: "way-out.txt", fileMissing: "never-was.txt" };
    for (const [name, path] of Object.entries(cases)) samples[name] = await failure(request("project.file", at({ path })));
    unlinkSync(join(project, "gone.txt"));
    samples.fileDeleted = await failure(request("project.file", at({ path: "gone.txt" })));
    samples.worktreeGone = await failure(request("project.file", at({ path: "README.md", worktreePath: join(tmp, "no-such-worktree") })));
    samples.projectUnknown = await failure(request("project.files", { projectId: "no-such-project" }));
    check(samples.fileHidden.code === "path_denied" && samples.fileHiddenMissing.code === "path_denied", `hidden: ${JSON.stringify(samples.fileHidden)}`);
    return Object.entries(samples).filter(([n]) => /^(file[A-Z]|worktree|project)/.test(n) && samples[n].message).map(([n, v]) => `${n}: ${v.code ?? "-"} ${v.message}`).join(" | ");
  });

  // --- Changes ---

  await step("app: project.changes with added, modified, deleted, renamed, binary, large and hidden files", async () => {
    write("README.md", "# Example\n\nmore\n");
    write("added.txt", "new\n");
    git(["add", "added.txt"]);
    write("untracked.txt", "untracked\n");
    git(["mv", "old-name.txt", "new-name.txt"]);
    write("logo.bin", Buffer.from([0, 9, 9, 9]));
    write("large.txt", "changed line\n".repeat(120_000));
    write("src/windows.ts", "const one = 1;\r\nconst two = 3;\r\n");
    write(".env", "EXAMPLE_ONLY=changed\n");
    git(["add", "-f", ".env"]);
    const changes = (samples.changes = await request("project.changes", at()));
    const file = (path) => changes.files.find((f) => f.relative === path);
    check(changes.branch === "main", `branch ${changes.branch}`);
    check(file("README.md")?.status === "modified" && file("README.md").lines.some((l) => l.kind === "add"), "no diff of README.md");
    check(file("added.txt")?.status === "added" && file("added.txt").staged && !file("added.txt").unstaged, JSON.stringify(file("added.txt")));
    check(file("untracked.txt")?.status === "untracked", JSON.stringify(file("untracked.txt")));
    check(file("gone.txt")?.status === "deleted", JSON.stringify(file("gone.txt")));
    check(file("logo.bin") && file("logo.bin").lines.length === 0, "a binary file has lines");
    check(file("large.txt") && file("large.txt").lines.length === 0, "a large diff has lines");
    check(file(".env")?.hidden === true && file(".env").lines.length === 0, "a sensitive file sends its content");
    check(!JSON.stringify(changes).includes("EXAMPLE_ONLY"), "the .env content is in the reply");
    check(file("src/windows.ts").lines.some((l) => l.kind === "add"), "no diff of the CRLF file");
    return changes.files.map((f) => `${f.relative}=${f.status}${f.staged ? "/staged" : ""}${f.unstaged ? "/unstaged" : ""} +${f.additions} -${f.deletions} (${f.lines.length})`).join(", ");
  });

  // --- Git ---

  const act = (action, fields = {}, id) => request("project.gitAction", at({ action, ...fields }), id);
  const status = () => request("project.git", at());
  const remote = join(tmp, "remote.git");
  const other = join(tmp, "other-clone");
  const hook = join(remote, "hooks", "pre-receive");
  const onRemote = () => commits(remote, "main");

  await step("app: no remote: project.git says so, sync and push are refused", async () => {
    const git_ = (samples.gitNoRemote = await status());
    check(git_.remote === false && git_.upstream === false && git_.branch === "main", JSON.stringify(git_));
    samples.gitSyncNoRemote = await failure(act("sync"));
    return samples.gitSyncNoRemote.message;
  });
  await step("app: stage, unstage, stage all, unstage all", async () => {
    const staged = async () => (await request("project.changes", at())).files.filter((f) => f.staged).map((f) => f.relative);
    await act("stage", { paths: ["README.md", "untracked.txt"] });
    check((await staged()).includes("untracked.txt") && (await staged()).includes("README.md"), `staged: ${await staged()}`);
    await act("unstage", { paths: ["untracked.txt"] });
    check(!(await staged()).includes("untracked.txt"), "it is still staged");
    await act("stageAll");
    check((await request("project.changes", at())).files.every((f) => f.staged && !f.unstaged), "not everything is staged");
    await act("unstageAll");
    check((await staged()).length === 0, `staged: ${await staged()}`);
    samples.gitStageMissing = await failure(act("stage", { paths: ["never-was.txt"] }));
  });
  await step("app: the computer writes a commit message", async () => {
    await act("stageAll");
    const reply = (samples.gitGenerate = await act("generate"));
    check(typeof reply.message === "string" && reply.message.length > 0, JSON.stringify(reply));
  });
  await step("app: commit, then nothing left to commit, and an empty message", async () => {
    await act("unstageAll");
    await act("stage", { paths: ["README.md"] });
    const before = commits();
    check(Object.keys(await act("commit", { message: "Change the readme" })).length === 0, "the reply is not empty");
    check(commits() === before + 1, "no commit");
    samples.gitNothingStaged = await failure(act("commit", { message: "Nothing" }));
    await act("stageAll");
    samples.gitEmptyMessage = await failure(act("commit", { message: "  " }));
    check(commits() === before + 1, "a refused commit was made");
    await act("commit", { message: "Everything else" });
    return `nothing staged: ${samples.gitNothingStaged.message.slice(0, 120)}`;
  });
  await step("app: publish a branch to a new bare remote", async () => {
    spawnSync("git", ["init", "-q", "--bare", "-b", "main", remote], { env: environment });
    git(["remote", "add", "origin", remote]);
    const before = (samples.gitUnpublished = await status());
    check(before.remote === true && before.remoteName === "origin" && before.upstream === false, JSON.stringify(before));
    await act("sync");
    check(onRemote() === commits(), "the remote has other commits");
    const after = (samples.gitPublished = await status());
    check(after.upstream === true && after.ahead === 0 && after.behind === 0, JSON.stringify(after));
  });
  await step("app: commit and push", async () => {
    write("push.txt", "one\n");
    await act("stageAll");
    await act("commit", { message: "Push this", push: true });
    check(onRemote() === commits() && git(["log", "-1", "--format=%s"], remote) === "Push this", "not pushed");
  });
  await step("app: a feature branch, ahead of the default branch", async () => {
    git(["switch", "-qc", "feature/phone"]);
    write("feature.txt", "feature\n");
    await act("stageAll");
    await act("commit", { message: "Feature work" });
    const state = (samples.gitFeature = await status());
    check(state.branch === "feature/phone" && state.defaultBranch === "main" && state.aheadOfDefault === 1 && state.upstream === false, JSON.stringify(state));
    await act("sync");
    samples.gitPullRequest = await failure(act("pr"));
    git(["switch", "-q", "main"]);
    return `a pull request without GitHub: ${samples.gitPullRequest.message.slice(0, 160)}`;
  });
  await step("app: sync with commits to pull", async () => {
    git(["clone", "-q", remote, other], tmp);
    git(["config", "user.name", "Other"], other);
    git(["config", "user.email", "other@example.com"], other);
    writeFileSync(join(other, "from-other.txt"), "theirs\n");
    git(["add", "."], other);
    git(["commit", "-qm", "Their change"], other);
    git(["push", "-q"], other);
    git(["fetch", "-q"]);
    const behind = (samples.gitBehind = await status());
    check(behind.behind === 1, JSON.stringify(behind));
    write("mine.txt", "mine\n");
    await act("stageAll");
    await act("commit", { message: "My change" });
    await act("sync");
    check(onRemote() === commits() && existsSync(join(project, "from-other.txt")), "not merged and pushed");
    return "a merge commit joins them";
  });
  // A desktop with hhoangg/zptah#347 says which commit it is on; it resumes a failed push under the same id.
  const newer = async () => typeof (await status()).head === "string";
  await step("app: a rejected push keeps the commit; the same id again is the old refusal, or resumes the push", async () => {
    writeFileSync(hook, "#!/bin/sh\necho 'the server said no' >&2\nexit 1\n");
    chmodSync(hook, 0o755);
    write("rejected.txt", "rejected\n");
    await act("stageAll");
    const before = { local: commits(), remote: onRemote() };
    samples.gitRejected = await failure(act("commit", { message: "Will be rejected", push: true }, "livetest-rejected"));
    check(commits() === before.local + 1 && onRemote() === before.remote, `local ${commits()}, remote ${onRemote()}`);
    unlinkSync(hook);
    const resumes = await newer();
    const retry = act("commit", { message: "Will be rejected", push: true }, "livetest-rejected");
    const again = resumes ? await retry.then(() => ({ message: "pushed" })) : await failure(retry);
    check(commits() === before.local + 1, "the same id committed again");
    check(!resumes || onRemote() === commits(), "the same id did not push");
    await act("sync");
    check(onRemote() === commits(), "a new id does not push it");
    return `refused: ${samples.gitRejected.message.slice(-100)}; same id after the remote recovered: ${again.message === samples.gitRejected.message ? "the old refusal (kept by the computer)" : again.message}`;
  });
  await step("app: a commit and push whose answer was lost runs once under its id", async () => {
    const lossy = await ctx.lossy("spare-git");
    write("once.txt", "once\n");
    await act("stageAll");
    const before = commits();
    const call = ["project.gitAction", at({ action: "commit", message: "Only once", push: true }), "livetest-git-once"];
    await lossy.lose(async () => {
      await until("the push", () => onRemote() === before + 1);
    }, call);
    await lossy.phone.request(...call);
    check(commits() === before + 1 && onRemote() === before + 1, `local ${commits()}, remote ${onRemote()}, from ${before}`);
    samples.gitIdReused = await failure(lossy.phone.request("project.gitAction", at({ action: "stageAll" }), "livetest-git-once"));
  });
  await step("app: a slow push answers pending; the same id waits for it and pushes once", async () => {
    writeFileSync(hook, "#!/bin/sh\nsleep 24\n");
    chmodSync(hook, 0o755);
    write("slow.txt", "slow\n");
    await act("stageAll");
    const before = commits();
    const first = await act("commit", { message: "Slow push", push: true }, "livetest-slow").then((ok) => ok, (error) => ({ code: error.code ?? null, message: error.message }));
    samples.gitSlow = first;
    check(first.pending === true || first.message === "Desktop did not answer", JSON.stringify(first));
    const last = await act("commit", { message: "Slow push", push: true }, "livetest-slow");
    check(!last.pending && commits() === before + 1 && onRemote() === before + 1, `${JSON.stringify(last)}; local ${commits()}, remote ${onRemote()}`);
    rmSync(hook);
    return `the first answer: ${first.pending ? "pending" : first.message}`;
  });
  await step("app: only on a desktop with #347: what was confirmed is checked, and a moved commit is told by its code", async () => {
    if (!(await newer())) return "skipped: this desktop has no head in project.git";
    const confirmed = (samples.gitHead = await status());
    check(confirmed.detached === false, JSON.stringify(confirmed));
    write("moved.txt", "moved\n");
    await act("stageAll");
    const before = commits();
    samples.gitMoved = await failure(act("commit", { message: "Confirmed elsewhere", push: true, expectedBranch: confirmed.branch, expectedHead: "0".repeat(40) }));
    check(samples.gitMoved.code === "repository_changed" && commits() === before, JSON.stringify(samples.gitMoved));
    const expected = { expectedBranch: confirmed.branch, expectedHead: confirmed.head };
    writeFileSync(hook, "#!/bin/sh\nexit 1\n");
    chmodSync(hook, 0o755);
    await failure(act("commit", { message: "Stops at the push", push: true, ...expected }, "livetest-moved"));
    unlinkSync(hook);
    write("new-since.txt", "new\n");
    await act("stageAll");
    // The phone drops the held id here; were it sent again, the desktop has to refuse and not commit.
    samples.gitAlreadyMade = await failure(act("commit", { message: "Stops at the push", push: true, ...expected }, "livetest-moved"));
    check(["commit_already_made", "repository_changed"].includes(samples.gitAlreadyMade.code) && commits() === before + 1, JSON.stringify(samples.gitAlreadyMade));
    await act("commit", { message: "What was staged since", push: true });
    check(onRemote() === commits() && commits() === before + 2, "the new files are not committed and pushed");
    return samples.gitAlreadyMade.code;
  });
  await step("app: detached HEAD", async () => {
    git(["checkout", "-q", "--detach"]);
    samples.gitDetached = await status();
    samples.changesDetached = await request("project.changes", at());
    write("detached.txt", "detached\n");
    await act("stageAll");
    samples.gitDetachedPush = await failure(act("commit", { message: "On no branch", push: true }));
    git(["switch", "-q", "main"]);
    return `branch ${JSON.stringify(samples.gitDetached.branch)}; push: ${samples.gitDetachedPush.message.slice(0, 120)}`;
  });
  await step("app: worktrees, and the changes of one", async () => {
    const tree = join(tmp, "example-site-tree");
    git(["worktree", "add", "-q", "-b", "tree-work", tree]);
    const trees = (samples.worktrees = await request("project.worktrees", at()));
    check(trees.worktrees.length === 1 && trees.worktrees[0].name === "tree-work", JSON.stringify(trees));
    writeFileSync(join(tree, "in-tree.txt"), "tree\n");
    const changes = await request("project.changes", at({ worktreePath: trees.worktrees[0].path }));
    check(changes.branch === "tree-work" && changes.files.some((f) => f.relative === "in-tree.txt"), JSON.stringify(changes));
  });

  // --- Vault ---

  const [value, changed] = VAULT_VALUES;
  await step("app: vault.add and vault.list, which carries no value", async () => {
    samples.vaultEmpty = await request("vault.list");
    check(samples.vaultEmpty.entries.length === 0, "the vault is not empty");
    samples.vaultAdded = await request("vault.add", { name: "Example shop", value, origin: "https://shop.example", username: "tester@example.com", note: "made up for a test" });
    await request("vault.add", { name: "Bare site", value, origin: "site.example" });
    await request("vault.add", { name: "No site", value });
    const list = (samples.vault = await request("vault.list"));
    check(list.entries.length === 3, JSON.stringify(list));
    check(!JSON.stringify([list, samples.vaultAdded]).includes(value), "a value came back");
  });
  await step("app: vault.update changes name, username and note without a passkey", async () => {
    samples.vaultUpdated = await request("vault.update", { name: samples.vaultAdded.added.id, newName: "Example shop 2", username: "", note: "" });
    const entry = (await request("vault.list")).entries.find((e) => e.id === samples.vaultAdded.added.id);
    check(entry.name === "Example shop 2" && !entry.username && !entry.note && entry.origin === "https://shop.example", JSON.stringify(entry));
  });
  await step("app: the vault's rules and limits", async () => {
    const add = (fields) => failure(request("vault.add", { name: "Rule", value, ...fields }));
    samples.vaultErrors = {
      duplicate: await add({ name: "bare site" }),
      publicSuffix: await add({ origin: "github.io" }),
      siteWithPath: await add({ origin: "https://shop.example/login" }),
      siteForm: await add({ origin: "not a site" }),
      longName: await add({ name: "n".repeat(121) }),
      longValue: await add({ value: "v".repeat(8193) }),
      longNote: await add({ note: "n".repeat(2001) }),
      longUsername: await add({ username: "u".repeat(513) }),
      emptyName: await add({ name: "  " }),
      noValue: await failure(request("vault.add", { name: "No value" })),
      emptyValue: await add({ value: "" }),
      missing: await failure(request("vault.update", { name: "no-such-entry", note: "x" })),
      renameOntoOther: await failure(request("vault.update", { name: "No site", newName: "Bare site" })),
    };
    check((await request("vault.list")).entries.length === 3, "a refused entry was saved");
    check(!JSON.stringify(samples.vaultErrors).includes("v".repeat(100)), "an error quotes the value");
    return Object.entries(samples.vaultErrors).map(([n, e]) => `${n}: ${e.code ?? "-"} ${e.message}`).join(" | ");
  });
  await step("app: reveal, remove, a new value and a new site need a passkey ticket", async () => {
    const id = samples.vaultAdded.added.id;
    samples.vaultTicket = {
      reveal: await failure(request("vault.reveal", { name: id }).then((r) => r)).catch((e) => ({ code: "not sent", message: e.message })),
    };
    // The app has no way to send reveal or remove at all.
    check(samples.vaultTicket.reveal.code === "MethodNotAllowed", `reveal: ${JSON.stringify(samples.vaultTicket.reveal)}`);
    samples.vaultTicket.remove = await failure(request("vault.remove", { name: id }));
    check(samples.vaultTicket.remove.code === "MethodNotAllowed", `remove: ${JSON.stringify(samples.vaultTicket.remove)}`);
    for (const [name, fields] of [["value", { value: changed }], ["origin", { origin: "https://other.example" }], ["forged", { value: changed, ticketVerified: true }]]) {
      samples.vaultTicket[name] = await failure(request("vault.update", { name: id, ...fields }));
    }
    const entry = (await request("vault.list")).entries.find((e) => e.id === id);
    check(entry.origin === "https://shop.example", "the site changed");
    return Object.entries(samples.vaultTicket).map(([n, e]) => `${n}: ${e.code}`).join(", ");
  });

  // --- Monos ---

  const mono = ctx.mono;
  /** Has the agent behind a chat run one of the app's own actions, as a Mono or the Chief does. */
  const agent = async (conversationId, action, input) => {
    const tag = `[app:${action} ${JSON.stringify(input)}]`;
    await request("conversation.send", { conversationId, text: tag });
    const result = await until(`the answer of ${action}`, async () => {
      const read = await request("conversation.read", { conversationId });
      const texts = read.turns.flatMap((t) => t.items.map((i) => i.text ?? ""));
      const found = texts.findLast((t) => t.startsWith(`App ${action}: `));
      return !read.busy && found;
    }, 30_000);
    check(!result.startsWith(`App ${action}: failed`), result);
    return result;
  };
  await step("app: create and update a Mono", async () => {
    const created = (samples.monoCreated = await request("mono.create"));
    check(typeof created.monoId === "string", JSON.stringify(created));
    ctx.spareMono = created.monoId;
    samples.monoUpdated = await request("mono.update", { monoId: created.monoId, name: "Test Mono", mascot: "cat", color: "#336699", addProject: projectId });
    await request("mono.update", { monoId: created.monoId, heartbeatMinutes: 30, acceptPeerMessages: false });
    await request("mono.update", { monoId: created.monoId, subsessions: { harness: "claude", model: "claude-test" } });
    await request("mono.update", { monoId: created.monoId, subsessions: null });
    const entry = await until("the change in the catalog", async () => (await request("workspace.list")).monos.find((m) => m.id === created.monoId && m.name === "Test Mono"));
    check(entry.projectIds?.includes(projectId), JSON.stringify(entry));
    samples.monoErrors = {
      mascot: await failure(request("mono.update", { monoId: created.monoId, mascot: "no-such" })),
      color: await failure(request("mono.update", { monoId: created.monoId, color: "red" })),
      heartbeat: await failure(request("mono.update", { monoId: created.monoId, heartbeatMinutes: 7 })),
      project: await failure(request("mono.update", { monoId: created.monoId, addProject: "no-such-project" })),
      access: await failure(request("mono.update", { monoId: created.monoId, runtimeMode: "full-access" })),
      gone: await failure(request("mono.profile", { monoId: "no-such-mono" })),
    };
    await request("mono.update", { monoId: created.monoId, removeProject: projectId });
    return Object.entries(samples.monoErrors).map(([n, e]) => `${n}: ${e.code ?? "-"} ${e.message}`).join(" | ");
  });
  await step("app: a Mono's board, changed by the agent and then by the phone", async () => {
    await agent(`mono:${mono}`, "board.add", { title: "Write the release notes", priority: "high", note: "from the agent" });
    await agent(`mono:${mono}`, "board.add", { title: "Wait for review", state: "waiting", waitingOn: "review", checkAt: "2027-01-02T09:00" });
    const board = (samples.board = await request("mono.board", { monoId: mono }));
    check(board.items.length === 2 && board.open === 2, JSON.stringify(board));
    const id = board.items.find((i) => i.title === "Write the release notes").id;
    const change = (fields) => request("mono.boardUpdate", { monoId: mono, id, ...fields });
    await change({ action: "note", body: "from the phone" });
    await change({ action: "priority", priority: "low" });
    samples.boardDone = await change({ action: "done" });
    check(samples.boardDone.closed === 1, JSON.stringify(samples.boardDone));
    await change({ action: "reopen" });
    const after = await change({ action: "delete" });
    check(after.items.length === 1, JSON.stringify(after));
    samples.boardMissing = await failure(change({ action: "done" }));
  });
  await step("app: a Mono's profile, documents, action log and actions", async () => {
    await agent(`mono:${mono}`, "artifacts.write", { kind: "document", title: "Plan", body: "# Plan\n\nA made-up plan.", summary: "The plan" });
    await agent(`mono:${mono}`, "habits.add", { name: "Morning check", instructions: "Look at the made-up list.", schedule: { kind: "daily", time: "09:00" } });
    const profile = (samples.monoProfileFull = await request("mono.profile", { monoId: mono }));
    for (const file of ["soul", "memory", "playbook"]) samples[`monoFile_${file}`] = await request("mono.file", { monoId: mono, file });
    check(profile.documents.length === 1 && profile.habits.length === 1, JSON.stringify({ documents: profile.documents, habits: profile.habits }));
    samples.document = await request("mono.document", { documentId: profile.documents[0].id });
    samples.actionLog = await request("mono.actionLog", { monoId: mono, limit: 50 });
    const newest = await request("mono.actionLog", { monoId: mono, limit: 1, outcome: "done" });
    check(newest.entries.length === 1 && newest.more === true, JSON.stringify(newest).slice(0, 300));
    const older = await request("mono.actionLog", { monoId: mono, limit: 50, before: newest.entries[0].seq });
    check(older.entries.every((e) => e.seq < newest.entries[0].seq), "the next page repeats rows");
    samples.runActionMissing = await failure(request("mono.runAction", { monoId: mono, actionId: "no-such-action" }));
    return `${profile.documents.length} documents, ${profile.habits.length} habits, ${samples.actionLog.entries.length} log rows`;
  });
  await step("app: a Mono's browser settings, and only lowering them", async () => {
    const settings = (samples.browserSettings = await request("mono.browserSettings", { monoId: mono }));
    check(settings.setting?.enabled === false, JSON.stringify(settings).slice(0, 300));
    samples.browserBlocked = await request("mono.browserUpdate", { monoId: mono, addBlocked: ["blocked.example"] });
    samples.browserOn = await failure(request("mono.browserUpdate", { monoId: mono, enabled: true }));
    check((await request("mono.browserSettings", { monoId: mono })).setting.enabled === false, "it was turned on");
    return `turning it on: ${samples.browserOn.code} ${samples.browserOn.message}`;
  });
  await step("app: the same command id again: what runs twice", async () => {
    const count = async () => (await request("workspace.list")).monos.length;
    const before = await count();
    await request("mono.create", {}, "livetest-mono-once");
    await request("mono.create", {}, "livetest-mono-once");
    const monos = (await count()) - before;
    const add = { name: "Once", value };
    await request("vault.add", add, "livetest-vault-once");
    // hhoangg/zptah#347 keeps a receipt: the same id gets the first answer. An older desktop says the name is taken.
    const again = await request("vault.add", add, "livetest-vault-once").then(
      () => "the first answer",
      (error) => error.message,
    );
    const entries = (await request("vault.list")).entries.filter((e) => e.name === "Once").length;
    check(entries === 1, `${entries} entries named Once`);
    return `mono.create made ${monos}; vault.add again: ${again}`;
  });

  // --- Sessions ---

  await step("app: start, rename, folders, archive and delete a session", async () => {
    const started = await request("session.start", { projectId, text: "A second session", harness: "claude", workspaceMode: "worktree" });
    const id = started.sessionId;
    const card = async () => (await request("workspace.list")).sessions.find((s) => s.id === id);
    await until("the new session", async () => (await card())?.busy === false, 30_000);
    await request("session.rename", { conversationId: id, title: "Renamed on the phone" });
    await until("the title", async () => (await card()).title === "Renamed on the phone");
    samples.folderCreated = await request("folder.create", { projectId, conversationIds: [id], name: "Phone work" });
    samples.workspaceFolders = await until("the folder", async () => {
      const list = await request("workspace.list");
      return JSON.stringify(list).includes("Phone work") && list;
    });
    const folderId = samples.folderCreated.folderId;
    await request("folder.rename", { projectId, folderId, name: "Phone work 2" });
    await request("folder.move", { projectId, conversationId: id, folderId: null });
    await request("folder.create", { projectId, conversationIds: [id], name: "Again" });
    // What the computer takes although it should not is kept as it answered.
    const answer = (promise) => promise.then((ok) => ({ accepted: ok }), (error) => ({ code: error.code ?? null, message: error.message }));
    samples.folderErrors = {
      missing: await answer(request("folder.rename", { projectId, folderId: "no-such-folder", name: "x" })),
      emptyTitle: await answer(request("session.rename", { conversationId: id, title: "  " })),
      monoRename: await answer(request("session.rename", { conversationId: `mono:${mono}`, title: "x" })),
    };
    const folder = (await request("folder.create", { projectId, conversationIds: [id], name: "To ungroup" })).folderId;
    await request("folder.delete", { projectId, folderId: folder });
    samples.sessionsPage = await request("sessions.list", { projectId, offset: 0, limit: 30 });
    await request("session.archive", { conversationId: id });
    await until("archived", async () => !(await card()) || (await card()).archived);
    await request("session.delete", { conversationId: id });
    await until("deleted", async () => !(await card()));
    await sleep(3000);
    samples.sessionGone = await answer(request("conversation.read", { conversationId: id }));
    return Object.entries(samples.folderErrors).map(([n, e]) => `${n}: ${e.message ?? `accepted ${JSON.stringify(e.accepted)}`}`).join(" | ") + ` | read after delete: ${samples.sessionGone.message ?? "still answered"}`;
  });
  await step("app: what a new session offers: models and access for a project", async () => {
    samples.projectModels = await request("models.list", { projectId });
    check(samples.projectModels.models?.length > 0 || samples.projectModels.current, JSON.stringify(samples.projectModels).slice(0, 300));
  });
  await step("app: cloud start options and instances are only read", async () => {
    for (const [name, method, params] of [["startOptions", "cloud.startOptions", { projectId }], ["instances", "cloud.instances", {}]]) {
      try {
        samples[name] = await request(method, params);
      } catch (error) {
        samples[name] = { code: error.code ?? null, message: error.message };
      }
    }
    return JSON.stringify({ startOptions: samples.startOptions, instances: samples.instances }).slice(0, 400);
  });

  // --- Chief ---

  await step("app: the Chief is off", async () => {
    samples.chiefOff = await request("chief.profile");
    samples.chiefProposalsOff = await request("chief.proposals");
    samples.chiefMachinesOff = await request("chief.machines");
    check(samples.chiefOff.enabled === false, JSON.stringify(samples.chiefOff));
    samples.chiefUpdateOff = await failure(request("chief.update", { name: "Nobody" }));
    return `update while off: ${samples.chiefUpdateOff.code}`;
  });
  await step("app: the Chief turned on at the computer: profile, update, machines", async () => {
    await ctx.turnChiefOn(mono);
    const profile = (samples.chiefProfile = await request("chief.profile"));
    check(profile.enabled === true && profile.allowWebSend === true, JSON.stringify(profile));
    samples.chiefUpdated = await request("chief.update", { name: "Boss", notifyOnDelivery: true, mascot: "cat", color: "#336699", emoji: null });
    check(samples.chiefUpdated.name === "Boss" && samples.chiefUpdated.notifyOnDelivery === true, JSON.stringify(samples.chiefUpdated));
    samples.chiefForbidden = await failure(request("chief.update", { allowWebSend: false }));
    const model = await request("chief.update", { model: "claude-test" });
    check(model.harness.model === "claude-test", JSON.stringify(model));
    check((await request("chief.update", { model: null })).harness.model === undefined, "the model is not back to the default");
    samples.chiefMachines = await request("chief.machines");
    samples.workspaceChief = await request("workspace.list");
    return `machines: ${JSON.stringify(samples.chiefMachines)}; forbidden: ${samples.chiefForbidden.code}`;
  });
  await step("app: run one of a Mono's actions", async () => {
    // Actions are made on the computer; this one was written there while the app was closed.
    const profile = (samples.monoProfileActions = await request("mono.profile", { monoId: mono }));
    check(profile.quickActions.length === 1, JSON.stringify(profile.quickActions));
    samples.runAction = await request("mono.runAction", { monoId: mono, actionId: profile.quickActions[0].id });
    check(samples.runAction.queued === true, JSON.stringify(samples.runAction));
    await until("the action in the chat", async () => {
      const read = await request("conversation.read", { conversationId: `mono:${mono}` });
      return !read.busy && read.turns.at(-1)?.items.some((i) => i.text?.includes("Echo: Say the made-up summary"));
    }, 30_000);
  });
  await step("app: the Chief proposes; the phone edits, sends and cancels", async () => {
    // The Chief names a session by the number its own overview shows.
    const overview = await agent("chief", "chief.overview", {});
    const number = Number(overview.match(/"sessions":\[\{"id":\s*(\d+)/)?.[1]);
    check(number > 0, overview);
    await agent("chief", "chief.propose", { sessionId: number, instruction: "Say the first thing" });
    const first = (samples.chiefProposals = await request("chief.proposals"));
    check(first.proposals.length === 1 && first.openCount === 1 && first.proposals[0].open, JSON.stringify(first));
    const proposalId = first.proposals[0].id;
    samples.chiefEdited = await request("chief.proposal.edit", { proposalId, instruction: "Say the second thing" });
    samples.chiefStale = await failure(request("chief.proposal.send", { proposalId, expectedInstruction: "Say the first thing" }));
    samples.chiefSent = await request("chief.proposal.send", { proposalId, expectedInstruction: "Say the second thing" });
    samples.chiefAfterSend = await request("chief.proposals");
    await agent("chief", "chief.propose", { sessionId: number, instruction: "Say a third thing" });
    const open = (await request("chief.proposals")).proposals.find((p) => p.open);
    samples.chiefCancelled = await request("chief.proposal.cancel", { proposalId: open.id });
    samples.chiefGone = await failure(request("chief.proposal.send", { proposalId: open.id, expectedInstruction: "Say a third thing" }));
    return `stale: ${samples.chiefStale.code} ${samples.chiefStale.message}; cancelled then sent: ${samples.chiefGone.message}`;
  });

  // --- A read-only device ---

  await step("app: a read-only device is refused every write of these pages", async () => {
    const reader = ctx.reader();
    await reader.confirmed("read");
    const session = (await request("workspace.list")).sessions.find((s) => !s.monoId).id;
    const git_ = (action, fields = {}) => ["project.gitAction", at({ action, ...fields })];
    const writes = [
      git_("stage", { paths: ["README.md"] }), git_("unstage", { paths: ["README.md"] }), git_("stageAll"), git_("unstageAll"),
      git_("generate"), git_("commit", { message: "no" }), git_("sync"), git_("pr"),
      ["vault.list", {}], ["vault.add", { name: "No", value }], ["vault.update", { name: "No site", note: "no" }],
      ["mono.create", {}], ["mono.update", { monoId: mono, name: "no" }], ["mono.boardUpdate", { monoId: mono, id: "x", action: "done" }],
      ["mono.runAction", { monoId: mono, actionId: "x" }], ["mono.browserSettings", { monoId: mono }], ["mono.browserUpdate", { monoId: mono, addBlocked: ["a.example"] }],
      ["mono.reset", { monoId: mono }],
      ["chief.update", { name: "no" }], ["chief.proposal.send", { proposalId: "x" }], ["chief.proposal.edit", { proposalId: "x", instruction: "no" }], ["chief.proposal.cancel", { proposalId: "x" }],
      ["session.start", { projectId, text: "no" }], ["session.rename", { conversationId: session, title: "no" }], ["session.archive", { conversationId: session }], ["session.delete", { conversationId: session }],
      ["folder.create", { projectId, conversationIds: [session], name: "no" }], ["folder.rename", { projectId, folderId: "x", name: "no" }], ["folder.move", { projectId, conversationId: session, folderId: null }], ["folder.delete", { projectId, folderId: "x" }],
    ];
    const before = { commits: commits(), remote: onRemote() };
    const wrong = [];
    for (const [method, params] of writes) {
      try {
        await reader.request(method, params);
        wrong.push(`${method} ${params.action ?? ""} was accepted`);
      } catch (error) {
        if (error.code !== "read_only") wrong.push(`${method} ${params.action ?? ""}: ${error.code} ${error.message}`);
        if (method === "vault.list") samples.vaultReadOnly = { code: error.code, message: error.message };
      }
    }
    check(wrong.length === 0, wrong.join("; "));
    check(commits() === before.commits && onRemote() === before.remote, "something was committed or pushed");
    return `${writes.length} calls refused`;
  });
}
