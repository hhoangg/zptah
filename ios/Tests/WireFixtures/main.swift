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
    check(mono.at == nil, "0 is no time")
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
    // The desktop leaves the header out (crates/zptah-conversation/src/conversation/mobile.rs).
    check(question.questions.allSatisfy { $0.header == nil }, "no header yet")
    check(question.questions.allSatisfy { !$0.id.isEmpty && !$0.prompt.isEmpty }, "ids and prompts")
} else { check(false, "the question was not read") }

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

// mono.profile
let profile = Wire.monoDetails(object("monoProfile"), now: Date(timeIntervalSince1970: 1_800_000_000))
check(profile.about == "Idle" && !profile.working && !profile.needsYou, "state and status line: \(profile.about)")
check(profile.stats.map(\.value) == ["0", "+0", "0"] && profile.contributions.count > 100, "today and contributions")
check(profile.heartbeatMinutes == 0 && profile.heartbeatIntervals == [15, 30, 60, 120] && profile.acceptsPeerMessages == true, "on its own")
check(profile.hardRules.map(\.id) == ["payments-ask"] && profile.browserLabel == "Off" && profile.resetFilesLabel == "Claude Code", "rules, browser, files")

print("\(count - failures)/\(count) wire fixture checks passed")
exit(failures == 0 ? 0 : 1)
