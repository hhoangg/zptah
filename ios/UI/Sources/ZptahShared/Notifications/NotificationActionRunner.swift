import Foundation
import ZptahUI

/// How an answer given from a notification ended. "Sent" words are only for a definite reply of the computer.
public enum NotificationOutcome: String, Sendable {
    case allowed, denied, paymentDenied, answered, replied
    /// It certainly did not leave the phone.
    case notSent
    /// It may have arrived.
    case unknown
    /// A button that does not fit what the notification carries: nothing was sent.
    case openToAnswer
    case alreadyAnswered, tooLate, readOnly, remoteOff, needsComputer, signedOut, noAccess, failed
    /// A reply to a session whose cloud instance is stopped: nothing was woken, and the words are kept.
    case stopped

    public var title: String {
        switch self {
        case .allowed: "Allowed once"
        case .denied: "Denied"
        case .paymentDenied: "Payment denied"
        case .answered: "Answer sent"
        case .replied: "Reply sent"
        case .notSent, .openToAnswer, .stopped: "Not sent"
        case .unknown: "Not known if it arrived"
        case .alreadyAnswered: "Already answered"
        case .tooLate: "Too late"
        case .readOnly: "This phone can only read"
        case .remoteOff: "Answering from here is off"
        case .needsComputer: "Not allowed from here"
        case .signedOut: "Signed out"
        case .noAccess: "No access"
        case .failed: "Not done"
        }
    }

    /// These go away by themselves after a few seconds (S247).
    public var isDone: Bool { [.allowed, .denied, .paymentDenied, .answered, .replied].contains(self) }
}

/// Why a call of an action did not give a result.
public enum ActionFailure: Error, Equatable {
    case offline, noAccess, signedOut
    /// The call did not leave the phone.
    case notSent
    /// The call may have reached the computer.
    case unknown
    case refused(code: String, message: String)
}

/// The computer an action goes to: the one in the payload, over a connection that is up.
@MainActor
public protocol ActionComputer: AnyObject {
    var canControl: Bool { get }
    var remoteApprovals: Bool { get }
    /// Throws `ActionFailure`. A call that changes something keeps its command id while its answer is missing.
    /// `command` names the decision: a change sent twice under it runs once.
    func request(_ method: String, _ params: [String: Any], command: String) async throws -> [String: Any]
    /// The core's second guard on a request of the computer's list (payment card, cut text, `answerable`).
    func mayAllow(_ approval: [String: Any]) -> Bool
    func close()
}

/// Answers exactly the request a notification shows, on the computer it came from, once.
@MainActor
public final class NotificationActionRunner {
    private let connect: (_ desktopId: String) async throws -> any ActionComputer
    /// Decisions on their way, or already given.
    private var taken: Set<String> = []

    public init(connect: @escaping (_ desktopId: String) async throws -> any ActionComputer) {
        self.connect = connect
    }

    /// Another account, or none: nothing taken before is remembered.
    public func reset() { taken = [] }

    /// `nil` when there is nothing to say: the decision was already taken, or "Try again" has nothing to try again.
    /// `typed` is the text of a text button. `signedIn` says whether the account that was there at the tap still is.
    public func run(_ button: String, _ payload: NotificationPayload, typed: String?, signedIn: () -> Bool) async -> NotificationPayload.Result? {
        var button = button, typed = typed
        // A new decision is a new command; only "Try again" of the same notification repeats one.
        var command = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        if button == NotificationButton.retry {
            guard let result = payload.result, result.state == .notSent, let again = result.retry, again != NotificationButton.retry else { return nil }
            button = again
            typed = result.text
            command = result.command ?? command
        }
        // The notification is gone once a button was used, so a sending button never ends in silence.
        guard let decision = Decision(button, payload, typed: typed) else { return button == NotificationButton.open ? nil : .init(state: .openToAnswer) }
        guard signedIn() else { return .init(state: .signedOut) }
        let key = [payload.desktopId, payload.conversationId, payload.requestId ?? "at:\(payload.at ?? 0)", decision.isReply ? "reply:\(typed ?? "")" : "answer"].joined(separator: "\u{0}")
        guard taken.insert(key).inserted else { return nil }
        let state = await send(decision, payload, command, signedIn)
        // Signed out while it ran: nothing about the old account is posted.
        guard signedIn() else { return nil }
        // Where nothing left the phone, the same button may be used again.
        if [.notSent, .noAccess, .readOnly, .remoteOff, .needsComputer, .signedOut, .stopped].contains(state) { taken.remove(key) }
        let sent = decision.isReply ? nil : decision.words(payload)
        switch state {
        case .notSent: return .init(state: state, retry: button, text: typed, command: command)
        case .answered: return .init(state: state, text: sent)
        case .stopped: return .init(state: state, text: typed)
        default: return .init(state: state)
        }
    }

    private enum Decision {
        case approval(allow: Bool)
        case browserDeny
        case choice(Int)
        case own(String)
        case reply(String)

        var isReply: Bool { if case .reply = self { true } else { false } }

        init?(_ button: String, _ payload: NotificationPayload, typed: String?) {
            let text = (typed ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            switch (button, payload.kind) {
            case (NotificationButton.allow, .approval): self = .approval(allow: true)
            case (NotificationButton.deny, .approval): self = .approval(allow: false)
            case (NotificationButton.deny, .browser): self = .browserDeny
            case (NotificationButton.answer, .question) where !text.isEmpty && payload.question?.answerable == true && payload.question?.allowCustom == true: self = .own(text)
            case (NotificationButton.reply, .finished) where !text.isEmpty: self = .reply(text)
            case (_, .question):
                guard let index = NotificationButton.option(button), payload.question?.answerable == true, payload.question?.options.indices.contains(index) == true else { return nil }
                self = .choice(index)
            default: return nil
            }
        }

        func words(_ payload: NotificationPayload) -> String? {
            switch self {
            case .own(let text): text
            case .choice(let index): payload.question?.options[index].label
            default: nil
            }
        }
    }

    private func send(_ decision: Decision, _ payload: NotificationPayload, _ command: String, _ signedIn: () -> Bool) async -> NotificationOutcome {
        // A forged or old button cannot allow what the rules would not offer: refused before anything is asked.
        if case .approval(allow: true) = decision, !NotificationRules.offersAllow(payload, canControl: true) { return .needsComputer }
        let computer: any ActionComputer
        do { computer = try await connect(payload.desktopId) } catch { return Self.outcome(error, sending: false) }
        defer { computer.close() }
        guard signedIn() else { return .signedOut }
        guard computer.canControl else { return .readOnly }
        var sending = false
        do {
            switch decision {
            case .approval(let allow):
                guard computer.remoteApprovals else { return .remoteOff }
                guard let requestId = payload.requestId else { return .alreadyAnswered }
                let read = try await computer.request("conversation.read", ["conversationId": payload.conversationId], command: command)
                let waiting = (read["approvals"] as? [[String: Any]] ?? []).first { $0["requestId"] as? String == requestId }
                guard let waiting else { return .alreadyAnswered }
                // The computer reuses request ids: the words have to be the ones shown, for a Deny too.
                // Both sides cut as the payload is, so that a long request is not taken for another one.
                if payload.content, payload.label != nil,
                   NotificationPayload.text(waiting["label"]) != NotificationPayload.text(payload.label)
                    || NotificationPayload.text(waiting["detail"], HiddenText.maxDetail) != NotificationPayload.text(payload.detail, HiddenText.maxDetail) { return .alreadyAnswered }
                if allow {
                    // What the computer says now decides, not only what the notification said.
                    guard ApprovalRequest.Risk.wire(waiting["risk"]) == .low, waiting["truncated"] as? Bool != true,
                          waiting["detail"] as? String == payload.detail, waiting["label"] as? String == payload.label,
                          computer.mayAllow(waiting) else { return .needsComputer }
                }
                guard signedIn() else { return .signedOut }
                sending = true
                _ = try await computer.request("session.answerApproval", ["conversationId": payload.conversationId, "requestId": requestId, "decision": allow ? "allow" : "deny"], command: command)
                return allow ? .allowed : payload.isAboutMoney ? .paymentDenied : .denied
            case .browserDeny:
                guard payload.chat.kind == .mono, let cardId = payload.requestId else { return .alreadyAnswered }
                let read = try await computer.request("mono.browserApprovals", ["monoId": payload.chat.id], command: command)
                guard read["remoteApprovals"] as? Bool == true else { return .remoteOff }
                guard (read["cards"] as? [[String: Any]] ?? []).contains(where: { $0["id"] as? String == cardId }) else { return .alreadyAnswered }
                guard signedIn() else { return .signedOut }
                sending = true
                _ = try await computer.request("mono.answerBrowserApproval", ["monoId": payload.chat.id, "approvalId": cardId, "decision": "deny"], command: command)
                return payload.isAboutMoney ? .paymentDenied : .denied
            case .choice, .own:
                guard let asked = payload.question, asked.answerable, let requestId = payload.requestId.flatMap({ Int($0) }) else { return .alreadyAnswered }
                let read = try await computer.request("conversation.read", ["conversationId": payload.conversationId], command: command)
                guard let question = read["question"] as? [String: Any], question["requestId"] as? Int == requestId,
                      let all = question["questions"] as? [[String: Any]], all.count == 1, let first = all.first,
                      first["id"] as? String == asked.id, first["prompt"] as? String == asked.prompt, first["multiSelect"] as? Bool != true
                else { return .alreadyAnswered }
                var reply: [String: Any] = ["kind": "answered", "answers": [asked.id: [String]()]]
                if case .choice(let index) = decision {
                    let option = asked.options[index]
                    guard (first["options"] as? [[String: Any]] ?? []).contains(where: { $0["id"] as? String == option.id && $0["label"] as? String == option.label })
                    else { return .alreadyAnswered }
                    reply["answers"] = [asked.id: [option.id]]
                } else if case .own(let text) = decision {
                    guard first["allowCustom"] as? Bool == true else { return .needsComputer }
                    reply["custom"] = [asked.id: text]
                }
                guard signedIn() else { return .signedOut }
                sending = true
                _ = try await computer.request("session.answerQuestion", ["conversationId": payload.conversationId, "requestId": requestId, "reply": reply], command: command)
                return .answered
            case .reply(let text):
                sending = true
                _ = try await computer.request("conversation.send", ["conversationId": payload.conversationId, "text": text], command: command)
                return .replied
            }
        } catch {
            return Self.outcome(error, sending: sending)
        }
    }

    /// Before the answer was sent, any failure means it was not. After, only a refusal is certain.
    private static func outcome(_ error: Error, sending: Bool) -> NotificationOutcome {
        switch error as? ActionFailure {
        case .noAccess?: return .noAccess
        case .signedOut?: return .signedOut
        case .refused(let code, let message)?:
            // An ended question has no code, only these words (`mobile_answer_question`, `answer_question`).
            if ["This question was already answered", "That question is no longer waiting for an answer", "The provider is no longer waiting for this answer"].contains(message) { return .tooLate }
            return switch code {
            case "needs_desktop": .needsComputer
            case "not_pending", "not_found": .tooLate
            case "read_only": .readOnly
            case "wake_required": .stopped
            case "timeout": sending ? .unknown : .notSent
            default: sending ? .failed : .notSent
            }
        case .offline?, .notSent?: return .notSent
        case .unknown?, nil: return sending ? .unknown : .notSent
        }
    }
}
