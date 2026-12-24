import CryptoKit
import Foundation

// Pure logic, compiled and tested by `ios/scripts/test-swift.sh`.

/// Everything this phone keeps for the signed-in account outside `AppModel`: marks, delivered notifications, shared
/// files, and whatever a later part adds (vault, widgets, the shared container of an extension).
///
/// A part that stores something about the account registers here how to remove it. `AppModel.clearAccount()` runs all
/// of them when the user signs out, when the server ends the session, and when another account signs in; there is no
/// second place to add it to. A cleaner must work without a link and without a session, and must not wait.
@MainActor
final class AccountData {
    private var cleaners: [String: () -> Void] = [:]

    /// `name` says what is removed. Registering it again replaces the cleaner.
    func onClear(_ name: String, _ clear: @escaping () -> Void) { cleaners[name] = clear }

    func clear() { for clear in cleaners.values { clear() } }
}

/// The command id of every call that did not succeed, so the user's retry of the same call carries the same id and the
/// computer answers it from its receipts instead of running it twice (`Mutator` in web/app/src/data/mutations.ts).
/// A stop is the one exception: repeating it is harmless and an old receipt would leave the instance billing, so every
/// confirmed stop is a new command.
@MainActor
final class CommandIds {
    struct Command: Equatable {
        let id: String
        fileprivate let key: String
        /// The parameters to send: the ones first sent under this id, where a later try may differ.
        var sent = ""
        /// An earlier send under this id never got its answer.
        var lost = false
    }

    /// The oldest go first; a retry comes soon or not at all.
    static let limit = 64
    private var ids: [(key: String, id: String, method: String, sent: String, lost: Bool)] = []
    /// A call's parameters can carry a typed secret (`vault.add`): only a digest under a key of this run is held.
    private let salt = SymmetricKey(size: .bits256)

    /// The held id of this very call, or a new one. `params` must be written with sorted keys. `tag` names the action
    /// inside a method, for `forgetCommits`. `sending` is what goes out when `params` leaves out a part that a later try
    /// of the same command may see changed. `outdated` says of what was first sent under a held id that this call is a
    /// new command all the same.
    func command(desktopId: String, method: String, params: String, tag: String? = nil, sending: String? = nil, outdated: (String) -> Bool = { _ in false }) -> Command {
        let text = Data([desktopId, method, params].joined(separator: "\u{0}").utf8)
        let key = HMAC<SHA256>.authenticationCode(for: text, using: salt).map { String(format: "%02x", $0) }.joined()
        let fresh = { UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() }
        if method == "cloud.stop" {
            // What was asked to run before this stop is an older decision: asked again, it is a new one. A move is
            // not: it makes an instance, and only its own answer ends it.
            ids.removeAll { Self.wakes.contains($0.method) }
            return Command(id: fresh(), key: key, sent: sending ?? params)
        }
        if let held = ids.first(where: { $0.key == key }) {
            guard outdated(held.sent) else { return Command(id: held.id, key: key, sent: held.sent, lost: held.lost) }
            ids.removeAll { $0.key == key }
        }
        let id = fresh()
        ids.append((key, id, tag.map { "\(method)#\($0)" } ?? method, sending ?? params, false))
        if ids.count > Self.limit { ids.removeFirst(ids.count - Self.limit) }
        return Command(id: id, key: key, sent: sending ?? params)
    }

    /// The cloud calls that only bring an existing instance up or keep it up.
    private static let wakes: Set<String> = ["cloud.resume", "cloud.retryStart", "cloud.keepRunning"]

    /// A cloud call that got through changes what the instance does, so an older one whose answer was lost is not the
    /// same decision any more: repeating its id would return the old answer. A move keeps its id (see above).
    func succeeded(_ command: Command, method: String = "") {
        let cloud = method.hasPrefix("cloud.")
        ids.removeAll { $0.key == command.key || (cloud && Self.wakes.contains($0.method)) }
    }
    /// The tree moved on (staged, synced, a pull request): a commit held from before is not the same commit any more.
    func forgetCommits() { ids.removeAll { $0.method == "project.gitAction#commit" } }
    func clear() { ids = [] }

    /// The answer to `command` did not arrive: the computer may have run it.
    func unanswered(_ command: Command) {
        if let at = ids.firstIndex(where: { $0.id == command.id }) { ids[at].lost = true }
    }

    /// The computer's sentence for a call it has not answered in time. The call goes on there.
    nonisolated static let notAnsweredYet = "Desktop did not answer"
    /// Whether the sentence, which comes without a code, says the call still runs there: also the one for a second
    /// send under the id of a call that has not ended.
    nonisolated static func isNotAnswered(_ message: String) -> Bool {
        message == notAnsweredYet || message.hasPrefix("Desktop is still working on this")
    }

    /// A reply arrived. With `pending` the computer is still at it, and the id is what asks it again.
    func answered(_ command: Command, method: String = "", reply: [String: Any]) {
        if reply["pending"] as? Bool != true { succeeded(command, method: method) }
    }

    /// The computer refused. It keeps how a `project.gitAction` ended under its id, a failure too, so trying again has
    /// to be a new command. Without an answer the id stays.
    func refused(_ command: Command, method: String, message: String) {
        if method == "project.gitAction", !Self.isNotAnswered(message) { succeeded(command) }
    }
}

/// Asks again, under the same command id, while the computer is still at a long action (`useRunGitAction` of the web
/// app).
@MainActor
enum LongCommand {
    /// Each round waits up to 20 s on the computer.
    nonisolated static let rounds = 15

    static func finish(
        rounds: Int = LongCommand.rounds,
        pause: () async throws -> Void,
        stillRunning: (Error) -> Bool,
        send: () async throws -> [String: Any]
    ) async throws -> [String: Any] {
        for round in 0..<rounds {
            if round > 0 { try await pause() }
            do {
                let reply = try await send()
                if reply["pending"] as? Bool != true { return reply }
            } catch where stillRunning(error) {}
        }
        return ["pending": true]
    }
}

/// The turns paged in above the ones a watch delivers. They are only shown while they join up with those.
struct EarlierTurns {
    private(set) var turns: [[String: Any]] = []
    /// What the last page said about turns before it; `nil` until one was asked for.
    private(set) var more: Bool?
    private var windowStart: String?

    /// The first turn held, so that a reopened watch starts there and leaves no gap.
    var first: String? { turns.first.flatMap(Self.id) }

    /// The watch delivers `window` now.
    mutating func watch(_ window: [String]) {
        guard let start = window.first else { return }
        defer { windowStart = start }
        guard !turns.isEmpty, start != windowStart else { return }
        // It reaches back into the pages, or it does not touch them any more: turns in between would be missing.
        let joined = turns.firstIndex { Self.id($0) == start } ?? 0
        turns.removeSubrange(joined...)
        if turns.isEmpty { more = nil }
    }

    /// A page of turns before `before`. One that was asked for before the turns changed is dropped.
    mutating func add(_ page: [[String: Any]], before: String, more: Bool) {
        guard before == first ?? windowStart else { return }
        turns = page + turns
        self.more = !page.isEmpty && more
    }

    private static func id(_ turn: [String: Any]) -> String? { turn["id"] as? String }
}

/// What a tap on a notification does: its computer may not be the one that is open.
enum NotificationRoute: Equatable {
    /// Answer or open here.
    case here
    /// Open that computer and show the chat; never answer, because the request was not read from it again.
    case other(desktopId: String)

    static func of(desktopId: String?, current: String?) -> NotificationRoute {
        guard let desktopId, desktopId != current else { return .here }
        return .other(desktopId: desktopId)
    }
}
