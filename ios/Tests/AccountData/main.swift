import Foundation

// What is kept for the account, the ids of commands, and which turns of a chat may be shown together.
// Run by ios/scripts/test-swift.sh.

var failures = 0, count = 0
func check(_ condition: Bool, _ name: String) {
    count += 1
    if !condition { failures += 1; print("FAIL \(name)") }
}

// An await makes this file run on the main actor, where the tested classes live.
await Task.yield()

// Clearing the account runs every cleaner once.
do {
    let data = AccountData()
    var cleared: [String] = []
    data.onClear("vault") { cleared.append("old vault") }
    data.onClear("vault") { cleared.append("vault") }
    data.onClear("widgets") { cleared.append("widgets") }
    data.clear()
    check(cleared.sorted() == ["vault", "widgets"], "every part clears itself: \(cleared)")
}

// A retry carries the id of the try before; anything else does not.
do {
    let ids = CommandIds()
    let send = { (text: String) in ids.command(desktopId: "A", method: "conversation.send", params: "{\"text\":\"\(text)\"}") }
    let first = send("hi")
    check(send("hi") == first, "the same call again has the same id")
    check((1...128).contains(first.id.utf8.count), "an id the core takes")
    check(send("hi!").id != first.id, "other words are another command")
    check(ids.command(desktopId: "B", method: "conversation.send", params: "{\"text\":\"hi\"}").id != first.id, "so is another computer")
    check(ids.command(desktopId: "A", method: "session.start", params: "{\"text\":\"hi\"}").id != first.id, "and another method")
    ids.succeeded(first)
    check(send("hi").id != first.id, "the same words sent again later are a new message")
    let kept = send("hi")
    ids.clear()
    check(send("hi").id != kept.id, "nothing is kept over a change of account")
    let oldest = send("0")
    for number in 1...CommandIds.limit { _ = send("\(number)") }
    check(send("\(CommandIds.limit)").id == send("\(CommandIds.limit)").id && send("0").id != oldest.id, "the oldest goes first")
}

// Every confirmed Stop is its own command: a repeated stop is harmless, the old answer to it is not.
do {
    let ids = CommandIds()
    let send = { (method: String) in ids.command(desktopId: "A", method: method, params: "{\"sessionId\":\"s\"}") }
    check(send("cloud.stop").id != send("cloud.stop").id, "a stop tried again is a new command")
    // What bills keeps its id until it is answered, so that a lost answer starts nothing twice.
    for method in ["cloud.resume", "cloud.retryStart", "cloud.keepRunning", "cloud.moveToCloud"] {
        check(send(method) == send(method), "\(method) asked again has the same id")
    }
    let resume = send("cloud.resume"), move = send("cloud.moveToCloud")
    _ = send("cloud.stop")
    check(send("cloud.resume") != resume, "a resume after a stop is a new decision")
    check(send("cloud.moveToCloud") == move, "a move is not dropped by a stop: it makes an instance")
    let again = send("cloud.resume")
    ids.succeeded(send("cloud.cancelMove"), method: "cloud.cancelMove")
    check(send("cloud.resume") != again, "another cloud change makes the resume a new one")
    check(send("cloud.moveToCloud") == move, "and still keeps the move")
    ids.succeeded(move, method: "cloud.moveToCloud")
    check(send("cloud.moveToCloud") != move, "its own answer ends it")
}

// A commit and push that failed at the push goes on from there, until the tree moves.
do {
    let ids = CommandIds()
    let commit = { ids.command(desktopId: "A", method: "project.gitAction", params: "{\"action\":\"commit\"}", tag: "commit") }
    let sync = ids.command(desktopId: "A", method: "project.gitAction", params: "{\"action\":\"sync\"}", tag: "sync")
    let first = commit()
    check(commit() == first, "asked again under its id")
    ids.forgetCommits()
    check(commit() != first, "after a stage or a sync it is another commit")
    check(ids.command(desktopId: "A", method: "project.gitAction", params: "{\"action\":\"sync\"}", tag: "sync") == sync, "only commits are forgotten")
}

func page(_ range: ClosedRange<Int>) -> [[String: Any]] { range.map { ["id": "t\($0)"] } }
func ids(_ range: ClosedRange<Int>) -> [String] { range.map { "t\($0)" } }
func held(_ turns: EarlierTurns) -> [String] { turns.turns.compactMap { $0["id"] as? String } }

// Earlier turns are shown only while they join up with the live ones.
do {
    var earlier = EarlierTurns()
    earlier.watch(ids(41...80))
    check(earlier.first == nil && earlier.more == nil, "nothing was paged in")
    earlier.add(page(21...40), before: "t41", more: true)
    earlier.add(page(21...40), before: "t41", more: true)
    check(held(earlier) == ids(21...40) && earlier.more == true && earlier.first == "t21", "one page, once: \(held(earlier))")
    earlier.watch(ids(41...81))
    check(held(earlier) == ids(21...40), "a new turn at the end changes nothing")

    var from = earlier
    from.watch(ids(21...85))
    check(held(from).isEmpty && from.more == nil, "the view starts at the first turn held: nothing twice")

    var gap = earlier
    gap.watch(ids(46...85))
    check(held(gap).isEmpty, "five turns would be missing in between: \(held(gap))")
    gap.add(page(1...20), before: "t21", more: false)
    check(held(gap).isEmpty, "a page that was asked for before the gap does not join either")
    gap.add(page(26...45), before: "t46", more: true)
    check(held(gap) == ids(26...45), "paging goes on from the new start")

    var inside = earlier
    inside.watch(ids(31...85))
    check(held(inside) == ids(21...30) && inside.more == true, "what the view covers is not shown twice: \(held(inside))")
    earlier.add([], before: "t21", more: true)
    check(earlier.more == false, "an empty page is the start of the chat")
}

// A Git action: its id stays while the computer has not said how it ended, and goes with that answer, good or bad.
do {
    let ids = CommandIds()
    let send = { ids.command(desktopId: "A", method: "project.gitAction", params: "{\"action\":\"sync\"}") }
    let first = send()
    ids.answered(first, reply: ["pending": true])
    check(send() == first, "a pending action is asked again under its id")
    ids.refused(first, method: "project.gitAction", message: CommandIds.notAnsweredYet)
    check(send() == first, "so is one the computer has not answered")
    ids.refused(first, method: "project.gitAction", message: "failed to push some refs")
    check(send() != first, "a failure is kept by the computer: trying again is a new command")
    let other = ids.command(desktopId: "A", method: "conversation.send", params: "{}")
    ids.refused(other, method: "conversation.send", message: "busy")
    check(ids.command(desktopId: "A", method: "conversation.send", params: "{}") == other, "a refused send keeps its id")
    let done = send()
    ids.answered(done, reply: [:])
    check(send() != done, "an answer ends the command")
}

// "Still working on this" is not how a command ended, and only a send without an answer marks its id.
do {
    let ids = CommandIds()
    let send = { ids.command(desktopId: "A", method: "project.gitAction", params: "{\"action\":\"sync\"}") }
    let first = send()
    ids.refused(first, method: "project.gitAction", message: "Desktop is still working on this; try again")
    check(send().id == first.id, "a second send of a running action keeps its id")
    check(send().lost == false, "nothing was lost yet")
    ids.unanswered(first)
    check(send().lost, "the next send knows the answer was lost")
}

struct Slow: Error {}
struct Broken: Error {}
func finish(_ answers: [Result<[String: Any], Error>]) async -> (reply: [String: Any]?, sent: Int) {
    var sent = 0
    let reply = try? await LongCommand.finish(rounds: 4, pause: {}, stillRunning: { $0 is Slow }) {
        defer { sent += 1 }
        return try answers[min(sent, answers.count - 1)].get()
    }
    return (reply, sent)
}
let slow = await finish([.failure(Slow()), .success(["pending": true]), .success(["url": "u"])])
check(slow.sent == 3 && slow.reply?["url"] as? String == "u", "asked until it is done: \(slow)")
let endless = await finish([.success(["pending": true])])
check(endless.sent == 4 && endless.reply?["pending"] as? Bool == true, "but not for ever: \(endless)")
let broken = await finish([.success(["pending": true]), .failure(Broken())])
check(broken.sent == 2 && broken.reply == nil, "another failure ends it")

// A notification is answered only on the computer that is open.
check(NotificationRoute.of(desktopId: "A", current: "A") == .here, "its computer is open")
check(NotificationRoute.of(desktopId: "A", current: "B") == .other(desktopId: "A"), "another one is")
check(NotificationRoute.of(desktopId: "A", current: nil) == .other(desktopId: "A"), "none is")
check(NotificationRoute.of(desktopId: nil, current: "B") == .here, "an old one names none")

print("\(count - failures)/\(count) account data checks passed")
exit(failures == 0 ? 0 : 1)
