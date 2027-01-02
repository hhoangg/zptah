import Foundation

/// A message the computer took together with a start. It drops it when the start fails, and says nothing to the
/// phone, so the phone keeps it until the chat shows its turn.
public struct WakingMessage: Hashable, Sendable {
    public var text: String
    public var attachments: [ComposerAttachment]
    public var since: Date
    /// The user's items the chat had when it was sent; `nil` when the chat was not read yet.
    var before: Set<String>?
    var seenStarting = false
    var availableSince: Date?

    /// The computer gives a start 15 minutes; a minute more for its answer to get here.
    static let limit: TimeInterval = 16 * 60
    /// How long the instance may still look as before, right after the computer took the message.
    static let startGrace: TimeInterval = 60
    /// How long a running instance may take to show the message.
    static let showGrace: TimeInterval = 180
}

extension ChatStore {
    /// The user's messages of the chat, by item. A message of files only shows as their count.
    var userItems: [(id: String, text: String?)] {
        items.compactMap { item in
            if case .user(let text) = item.content { return (item.id, text) }
            if case .notice = item.content, item.id.hasSuffix("/files") { return (item.id, nil) }
            return nil
        }
    }

    /// What `userItems` holds now, to tell a later message from these.
    var sentBefore: Set<String>? { items.isEmpty && !isNew ? nil : Set(userItems.map(\.id)) }

    /// Whether the chat shows `text` as a message later than the ones in `before`.
    func shows(_ text: String, after before: Set<String>?) -> Bool {
        guard let before else { return false }
        let all = userItems
        let start = all.lastIndex { before.contains($0.id) }.map { $0 + 1 } ?? 0
        let wanted = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return all[start...].contains { item in
            guard !before.contains(item.id) else { return false }
            guard let shown = item.text else { return wanted.isEmpty }
            return shown.trimmingCharacters(in: .whitespacesAndNewlines) == wanted
        }
    }

    /// Follows the message that waits for a start, and drops what the chat turns out to have. Nothing is sent from
    /// here: a message that did not get there is shown as unsent, for the user to send.
    public func checkOutbox(now: Date = Date(), computer: String = "The computer") {
        if let unsent, unsent.mayStillShow, shows(unsent.text, after: unsent.before) { self.unsent = nil }
        guard var waking = writing.waking else { return }
        if shows(waking.text, after: waking.before) {
            writing.waking = nil
            wakeSent = false
            return
        }
        // Read for the first time: what is there now is not told apart from the message.
        if waking.before == nil, !items.isEmpty || isNew { waking.before = Set(userItems.map(\.id)) }
        let age = now.timeIntervalSince(waking.since)
        var problem: SendProblem?
        var doubt = false
        if let cloud, !cloud.startFailed, cloud.starting || cloud.state == .starting {
            waking.seenStarting = true
            waking.availableSince = nil
        } else if let cloud, !cloud.startFailed, cloud.state == .available {
            let since = waking.availableSince ?? now
            waking.availableSince = since
            if now.timeIntervalSince(since) >= WakingMessage.showGrace {
                doubt = true
                problem = SendProblem(cause: .cloud, title: "The chat does not show your message", message: "Check on \(computer) before sending it again.")
            }
        } else if cloud != nil, waking.seenStarting || age >= WakingMessage.startGrace {
            problem = SendProblem(cause: .cloud, title: "The instance did not start", message: "Your message is kept here. Send it again when you are ready.")
        }
        if problem == nil, age >= WakingMessage.limit {
            doubt = true
            problem = SendProblem(cause: .cloud, title: "The instance was not ready in time", message: "Check the chat before sending it again.")
        }
        guard let problem else {
            writing.waking = waking
            return
        }
        writing.waking = nil
        wakeSent = false
        var unsent = UnsentMessage(text: waking.text, attachments: waking.attachments, problems: [problem])
        unsent.kept = true
        unsent.doubt = doubt
        unsent.before = waking.before
        keep(unsent)
    }

    /// Only one message can wait to be tried again, and another goes back into the box. The one that may have arrived
    /// keeps the place: from the box it would be sent as a new message.
    func keep(_ message: UnsentMessage) {
        var shown = message
        var boxed: UnsentMessage?
        if let older = unsent, older.text != message.text {
            if older.mayHaveArrived, !message.mayHaveArrived {
                shown = older
                boxed = message
                error = message.problems.first?.title
            } else {
                boxed = older
            }
        }
        if let boxed {
            put(boxed.text)
            attachments += boxed.attachments
        }
        unsent = shown
    }

    /// "Try again". After a lost answer it repeats the same request, so the computer answers from what it did the
    /// first time. Otherwise it wakes nothing: a stopped instance asks again.
    @discardableResult
    public func retry(with backend: any Backend, computer: String) async -> Bool? {
        guard let message = unsent else { return false }
        return await deliver(message.text, message.attachments, wake: message.lost && message.wake, command: message.command, with: backend, computer: computer)
    }
}
