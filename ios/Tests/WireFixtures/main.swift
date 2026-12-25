// Maps the replies and watch frames of a real desktop with ZptahWire. The samples come from a live run
// (ios/scripts/test-live.sh --fixtures ios/Tests/WireFixtures/samples), with made-up ids, paths and times.
// Run: ios/scripts/test-swift.sh
import Foundation
import ZptahUI
import ZptahWire

var failures = 0
var count = 0
func check(_ condition: Bool, _ what: String, line: Int = #line) {
    count += 1
    if !condition { failures += 1; print("FAIL line \(line): \(what)") }
}

let folder = URL(fileURLWithPath: CommandLine.arguments[1])
func sample(_ name: String) -> Any {
    do { return try JSONSerialization.jsonObject(with: Data(contentsOf: folder.appendingPathComponent("\(name).json"))) }
    catch { print("FAIL \(name).json: \(error)"); exit(1) }
}
func object(_ name: String) -> [String: Any] { sample(name) as? [String: Any] ?? [:] }
func turns(_ json: Any?) -> [[String: Any]] { json as? [[String: Any]] ?? [] }
func chat(_ json: Any?, speaker: MonoSummary? = nil) -> [ChatItem.Content] {
    Wire.chat(turns: turns(json), speaker: speaker, now: Date(timeIntervalSince1970: 1_800_000_000)).map(\.content)
}

// workspace.list
let workspace = Wire.workspace(object("workspace"))
check(workspace.projects.map(\.name) == ["example-site"] && workspace.projects.first?.branch == "main", "project: \(workspace.projects)")
check(workspace.sessions.count == 1, "one session")
if let session = workspace.sessions.first {
    check(session.title == "Say hello" && session.project == "example-site" && session.projectId == workspace.projects.first?.id, "session names its project: \(session)")
    check(session.place == "main" && session.cloudKind == nil, "a local session shows its branch")
    check(session.status == .idle && session.agent == "claude", "status and agent")
    check(session.at.timeIntervalSince1970 > 1_799_000_000, "a time in milliseconds")
    check((session.context?.used ?? 0) > 0 && session.context?.window == 200_000 && session.context?.compactWindow == "standard", "context meter")
}
check(workspace.monos.count == 1, "one Mono")
if let mono = workspace.monos.first {
    check(mono.activity == .idle && mono.line == "No messages yet" && !mono.name.isEmpty, "a new Mono: \(mono)")
    check(mono.at != nil, "when it was last active")
}
check(workspace.inbox.isEmpty, "nothing waits")

let waiting = Wire.workspace(object("workspaceWaiting"))
check(waiting.sessions.first?.status == .needsYou && waiting.inbox.count == 1, "a waiting session is in the inbox")
if case .waiting(let item)? = waiting.inbox.first { check(item.kind == .approval && item.title == "Say hello", "as an approval") } else { check(false, "inbox item") }

// A watch: the first frame, a finished turn, a frame in the middle of an answer
if let first = chat(object("snapshot")["turns"]).first { check(first == .user("Say hello"), "the message first: \(first)") } else { check(false, "snapshot is empty") }
let done = chat(sample("turns"))
check(done.first == .user("Say hello") && done.last == .text("Echo: Say hello"), "message and answer: \(done)")
if let work = done.compactMap({ if case .work(let label, let running, let detail) = $0 { return (label, running, detail) } else { return nil } }).first {
    check(!work.1 && work.0.contains("1 step"), "worked label: \(work.0)")
    check(work.2?.steps.map(\.label) == ["Read README.md"] && work.2?.steps.first?.kind == .read, "steps: \(String(describing: work.2))")
    check(work.2?.metrics?.inputTokens == 1200 && work.2?.metrics?.outputTokens == 80, "tokens")
} else { check(false, "no work line") }
let streaming = chat(object("patch")["turns"])
check(streaming.contains { if case .text(let text) = $0 { return text.hasPrefix("Line 1: đang viết 🙂") } else { return false } }, "text while it streams")
check(streaming.contains { if case .work(_, true, _) = $0 { return true } else { return false } }, "a running turn")
check(turns(object("read")["turns"]).count >= 2 && !chat(object("read")["turns"]).isEmpty, "conversation.read")

// Approvals and questions
for (name, cut) in [("approval", false), ("approvalCut", true)] {
    let list = object(name)["approvals"] as? [[String: Any]] ?? []
    check(list.count == 1 && list[0]["requestId"] is String && list[0]["label"] as? String == "Allow Bash?", "\(name): what ChatModel reads")
    check((list.first?["detail"] as? String)?.contains("command") == true && list.first?["truncated"] as? Bool == cut, "\(name): detail and truncated")
    check(object(name)["busy"] as? Bool == true, "\(name): the turn runs on")
}
if let question = (object("question")["question"] as? [String: Any]).flatMap(QuestionPrompt.init) {
    check(question.requestId > 0 && question.questions.count == 2, "both questions: \(question)")
    check(question.questions.map(\.multiSelect) == [false, true] && question.questions.allSatisfy(\.allowCustom), "one choice, then several")
    check(question.questions.first?.options.map(\.label) == ["Green", "Blue"], "options in order")
    check(question.questions.first?.options.first?.detail == "Like the logo", "and what each one means")
    // The desktop these samples are from leaves the header out (hhoangg/zptah#348 adds it).
    check(question.questions.allSatisfy { $0.header == nil }, "no header from this computer")
    check(question.questions.allSatisfy { !$0.id.isEmpty && !$0.prompt.isEmpty }, "ids and prompts")
} else { check(false, "the question was not read") }

// What a desktop with hhoangg/zptah#347 and #348 adds. The samples above are from one without them.
let lowList = object("approvalLow")["approvals"] as? [[String: Any]] ?? []
check(ApprovalRequest.Risk.wire(lowList.first?["risk"]) == .low, "an ordinary file edit is low")
if let question = (object("questionHeader")["question"] as? [String: Any]).flatMap(QuestionPrompt.init) {
    check(question.questions.map(\.header) == ["Color", "Pages"], "the headers of the questions")
} else { check(false, "the question with headers was not read") }
let headStatus = Wire.gitStatus(object("gitHead"))
check(!headStatus.detached && headStatus.head?.count == 40 && headStatus.expectation?.branch == "main", "the commit a confirm screen names: \(headStatus)")

// A Mono's chat names who speaks
let speaker = workspace.monos.first
let mono = chat(sample("mono"), speaker: speaker)
check(mono.contains(.user("Hello Mono")), "the message to the Mono")
check(mono.contains { if case .speaker(let name, _, _) = $0 { return name == speaker?.name } else { return false } }, "the Mono speaks: \(mono)")
if case .day? = mono.first {} else { check(false, "the day first") }

// The other reads
if let catalog = Wire.catalog(object("models")) {
    check(catalog.harness == "claude" && !catalog.model.isEmpty && catalog.access == "supervised" && catalog.account == "default", "current choice: \(catalog)")
    check(Set(catalog.accounts.map(\.provider)) == ["claude", "codex"] && catalog.accessModes.count == 3, "accounts and access")
    check(!catalog.accessModes.contains { $0.id == "full-access" }, "full access is not offered")
} else { check(false, "models.list was not read") }
check(Wire.usage(object("usage")).isEmpty, "an account without meters shows no usage")
let commands = Wire.commands(object("commands"))
check(commands.contains { $0.id == "plan" && $0.isMode && $0.available } && commands.contains { $0.id == "btw" && !$0.isMode }, "commands: \(commands.map(\.id))")
let cards = Wire.browserApprovals(object("browserApprovals"), chat: ChatRef(.mono, id: "m", title: "M"), asker: "M")
check(cards.cards.isEmpty && cards.remoteApprovals, "no browser card, answers allowed")
let oneCard = Wire.browserApprovals(object("browserApprovalsCard"), chat: ChatRef(.mono, id: "m", title: "M"), asker: "M")
check(oneCard.cards.map(\.id) == ["card-1"] && oneCard.cards.first?.answerable == false, "one money card, Deny only")

// mono.profile
let profile = Wire.monoDetails(object("monoProfile"), now: Date(timeIntervalSince1970: 1_800_000_000))
check(profile.about == "Idle" && !profile.working && !profile.needsYou, "state and status line: \(profile.about)")
check(profile.stats.map(\.value) == ["0", "+0", "0"] && profile.contributions.count > 100, "today and contributions")
check(profile.heartbeatMinutes == 0 && profile.heartbeatIntervals == [15, 30, 60, 120] && profile.acceptsPeerMessages == true, "on its own")
check(profile.hardRules.map(\.id) == ["payments-ask"] && profile.browserLabel == "Off" && profile.resetFilesLabel == "Claude Code", "rules, browser, files")

// The pages beside chat. A refusal is kept as the desktop answered it: `{code, message}`.
func refusal(_ name: String) -> (code: String, message: String) {
    let json = object(name)
    return (json["code"] as? String ?? "", json["message"] as? String ?? "")
}
func nested(_ name: String, _ key: String) -> (code: String, message: String) {
    let json = object(name)[key] as? [String: Any] ?? [:]
    return (json["code"] as? String ?? "", json["message"] as? String ?? "")
}
let now = Date(timeIntervalSince1970: 1_800_000_000)

// Files
let entries = Wire.projectEntries(object("files"))
check(entries.prefix(while: \.isDirectory).map(\.name) == ["docs", "src"], "folders first: \(entries.map(\.name))")
check(entries.contains { $0.name == "ignored.log" && $0.ignored } && !entries.contains { $0.name == ".env" || $0.name == ".git" }, "ignored is marked, hidden is left out")
check(Wire.fileMatches(object("search")).contains { $0.path == "src/app.ts" && $0.folder == "src" }, "a search result")
if let file = Wire.projectFileContent(object("file")) {
    check(file.path == "src/app.ts" && !file.truncated && file.lines.count == 2, "no empty line after the last: \(file.lines.count)")
    check(file.lines.first?.map(\.text).joined() == "export const greeting = \"hello\";" && file.lines.first?.contains { $0.color != nil } == true, "coloured runs")
} else { check(false, "project.file was not read") }
for name in ["fileCrlf", "fileCrlfCode"] {
    let lines = Wire.projectFileContent(object(name))?.lines ?? []
    check(lines.count == 2 && !lines.joined().contains { $0.text.unicodeScalars.contains("\r") }, "\(name): CRLF lines: \(lines)")
}
for (name, expected) in [
    ("fileHidden", FileFailure.hidden), ("fileHiddenMissing", .hidden), ("fileTooLarge", .tooLarge(megabytes: 8)), ("fileBinary", .binary),
    ("fileOutside", .outside), ("fileSymlinkOutside", .outside), ("filesOutside", .outside), ("fileMissing", .missing),
    ("fileDeleted", .missing), ("filesMissing", .missing), ("worktreeGone", .unreadable), ("projectUnknown", .unreadable),
] {
    let said = refusal(name)
    check(!said.message.isEmpty && FileFailure.from(code: said.code, message: said.message) == expected, "\(name): \(said)")
}

// Changes
let changes = Wire.projectChanges(object("changes"))
func changed(_ path: String) -> ChangedFile? { changes.files.first { $0.path == path } }
check(changes.branch == "main" && changed("added.txt")?.isStaged == true && changed("untracked.txt")?.status == "untracked", "staged and untracked")
check(changed("gone.txt")?.status == "deleted" && changed(".env")?.hidden == true && changed(".env")?.lines.isEmpty == true, "deleted, and a hidden file without lines")
check(changed("logo.bin")?.lines.isEmpty == true && changed("large.txt")?.lines.isEmpty == true && changed("large.txt")?.additions == 120_000, "binary and large have no lines")
// A rename arrives as the old path deleted and the new one added.
check(changed("old-name.txt")?.status == "deleted" && changed("new-name.txt")?.status == "added", "a rename")
check(changed("README.md")?.lines.contains { $0.kind == .add && $0.text == "more" && $0.newNumber != nil } == true, "a diff line")
let crlf = changed("src/windows.ts")?.lines ?? []
check(!crlf.isEmpty && !crlf.contains { $0.text.unicodeScalars.contains("\r") }, "a CRLF diff: \(crlf)")
check(Wire.changeMarks(object("changes"))["untracked.txt"] == "U", "marks of the tree")

// Git
let noRemote = Wire.gitStatus(object("gitNoRemote"))
check(noRemote.remote.isEmpty && noRemote.syncStep == nil && noRemote.branch == "main", "no remote: \(noRemote)")
// A published branch with nothing to send or fetch has nothing to sync.
check(Wire.gitStatus(object("gitUnpublished")).syncStep == .publish && Wire.gitStatus(object("gitPublished")).syncStep == nil, "publish, then nothing to sync")
check(Wire.gitStatus(object("gitBehind")).behind == 1, "commits to pull")
let feature = Wire.gitStatus(object("gitFeature"))
check(feature.branch == "feature/phone" && !feature.onDefaultBranch && feature.aheadOfDefault == 1 && feature.pullRequest == nil, "a feature branch: \(feature)")
let detached = Wire.gitStatus(object("gitDetached"))
// The desktop names the commit where a branch would be and says nothing else about a detached HEAD.
check(!detached.branch.isEmpty && !detached.upstream && detached.syncStep == .publish, "detached: \(detached)")
check(Wire.gitReply(object("gitGenerate")).message == "Update the example files", "the written message")
func gitFailure(_ name: String) -> GitFailure { GitFailure.from(code: refusal(name).code, message: refusal(name).message) }
check(gitFailure("gitSyncNoRemote") == .noRemote, "no remote: \(gitFailure("gitSyncNoRemote"))")
if case .other(let said) = gitFailure("gitPullRequest") { check(said.contains("gh auth login"), "a signed out gh says how to sign in: \(said)") } else { check(false, "signed out is not 'not installed': \(gitFailure("gitPullRequest"))") }
check(GitFailure.from(code: "", message: "GitHub CLI (`gh`) is not installed.") == .noGitHubCLI, "a missing gh")
if case .other(let said) = gitFailure("gitRejected") { check(said.contains("the server said no"), "what the server said: \(said)") } else { check(false, "rejected push") }

// Vault
let vault = Wire.vaultEntries(object("vault"))
check(vault.count == 3 && vault.contains { $0.name == "Example shop" && $0.site == "shop.example" && $0.username == "tester@example.com" }, "entries: \(vault.map(\.name))")
check(vault.contains { $0.name == "No site" && $0.origin.isEmpty } && Wire.vaultEntries(object("vaultEmpty")).isEmpty, "without a site, and none")
func vaultFailure(_ key: String) -> VaultFailure { VaultFailure.from(code: nested("vaultErrors", key).code, message: nested("vaultErrors", key).message, fallback: .notSaved) }
for key in ["duplicate", "renameOntoOther"] {
    if case .field(let fields) = vaultFailure(key) { check(fields.name != nil, "\(key) marks the name") } else { check(false, "\(key): \(vaultFailure(key))") }
}
if case .field(let fields) = vaultFailure("publicSuffix") { check(fields.origin == VaultFieldErrors.sharedSite, "a shared site") } else { check(false, "public suffix") }
for key in ["siteWithPath", "siteForm"] {
    if case .field(let fields) = vaultFailure(key) { check(fields.origin == VaultFieldErrors.siteForm, "\(key) marks the site") } else { check(false, "\(key): \(vaultFailure(key))") }
}
check(vaultFailure("missing") == .gone, "a missing entry")
check(VaultFailure.from(code: refusal("vaultReadOnly").code, message: refusal("vaultReadOnly").message, fallback: .unreadable) == .lostControl, "read only")
// The phone refuses what the computer refused for its size before sending it.
let long = VaultFieldErrors.check(VaultDraft(name: String(repeating: "n", count: 121), value: String(repeating: "v", count: 8193), username: String(repeating: "u", count: 513), note: String(repeating: "n", count: 2001)), adding: true)
check(long.name != nil && long.value != nil && long.username != nil && long.note != nil, "the computer's limits")

// Monos
let board = Wire.board(object("board"))
check(board.open == 2 && board.tasks.first { $0.title == "Write the release notes" }?.priority == .high, "the board: \(board.tasks)")
check(board.tasks.first { $0.title == "Wait for review" }?.lane == .waiting, "a waiting task")
check(Wire.board(object("boardDone")).tasks.contains { $0.lane == .closed }, "a done task")
let log = Wire.log(object("actionLog"), now: now)
check(!log.entries.isEmpty && log.entries.allSatisfy { !$0.what.isEmpty && !$0.outcome.isEmpty } && !log.classes.isEmpty && !log.outcomes.isEmpty, "the action log: \(log.entries.count)")
let details = Wire.monoDetails(object("monoProfileFull"), now: now)
check(details.documents.map(\.title) == ["Plan"] && details.habits.map(\.name) == ["Morning check"], "documents and habits")
check(details.habits.first?.paused == false && details.habits.first?.schedule.contains("09:00") == true, "a habit: \(String(describing: details.habits.first))")
check(Wire.monoDetails(object("monoProfileActions"), now: now).actions.map(\.name) == ["Summarise"], "an action")
check(Wire.document(object("document")).markdown.hasPrefix("# Plan"), "the document")
let browser = Wire.browser(object("browserSettings"))
check(browser?.enabled == false && browser?.fullAutoWarning.isEmpty == false, "browser off")
check(Wire.browser(object("browserBlocked"))?.blocked == ["https://blocked.example"], "a blocked site: \(String(describing: Wire.browser(object("browserBlocked"))?.blocked))")

// Chief
check(Wire.chiefProfile(object("chiefOff")) == nil && Wire.chiefCommands(object("chiefProposalsOff")).proposals.isEmpty, "off")
check(Wire.chiefMachines(object("chiefMachines"), now: now).isEmpty, "no other machine")
if let chief = Wire.chiefProfile(object("chiefUpdated")) {
    check(chief.name == "Boss" && chief.allowsSend && chief.tellsWhenDelivered && chief.runsWith == "Claude Code", "the Chief: \(chief)")
} else { check(false, "the Chief was not read") }
check(Wire.workspace(object("workspaceChief")).chief != nil, "the Chief's row")
// Right after the computer's app restarted it has no time for a Mono yet: 0.
check(Wire.workspace(object("workspaceChief")).monos.allSatisfy { $0.at == nil }, "0 is no time")
let waitingCommands = Wire.chiefCommands(object("chiefProposals"))
check(waitingCommands.openCount == 1 && waitingCommands.proposals.first?.open == true && waitingCommands.proposals.first?.instruction == "Say the first thing", "a waiting command")
let sent = (object("chiefSent")["proposal"] as? [String: Any]).flatMap(Wire.chiefProposal)
check(sent?.open == false && sent?.note != nil, "a sent command: \(String(describing: sent))")
check((object("chiefCancelled")["proposal"] as? [String: Any]).flatMap(Wire.chiefProposal)?.open == false, "a cancelled one")

// Sessions and cloud
check(Wire.worktrees(object("worktrees")).map(\.name) == ["tree-work"], "a worktree")
let cloud = Wire.cloudOptions(object("startOptions"))
check(cloud.kinds.count == 2 && cloud.kinds.allSatisfy { !$0.ready } && cloud.sizes.count == 5 && cloud.branches.contains("main") && cloud.machines.isEmpty, "cloud options: \(cloud)")
let folders = Wire.workspace(object("workspaceFolders"))
check(folders.folders.contains { $0.name == "Phone work" }, "the new folder: \(folders.folders)")
if let offered = Wire.catalog(object("projectModels")) {
    check(!offered.harness.isEmpty && !offered.accessModes.contains { $0.id == "full-access" }, "what a new session offers: \(offered)")
} else { check(false, "models.list of a project was not read") }
let project = workspace.projects[0]
check(!Wire.sessionPage(object("sessionsPage"), project: project).sessions.isEmpty, "a page of sessions")

print("\(count - failures)/\(count) wire fixture checks passed")
exit(failures == 0 ? 0 : 1)
