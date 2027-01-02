import Foundation
import ZptahUI

/// The buttons of a notification. A push sender sets `aps.category`; the held view narrows the buttons to these rules,
/// and the app checks them again, against the computer, before anything is sent.
public enum NotificationCategory: String, CaseIterable, Sendable {
    case approvalLow = "APPROVAL_LOW", approval = "APPROVAL", payment = "PAYMENT", question = "QUESTION"
    case finished = "FINISHED", open = "OPEN", notSent = "NOT_SENT", view = "VIEW"

    /// The line shown while iOS hides previews (S245).
    public var placeholder: String {
        switch self {
        case .approvalLow, .approval, .payment, .question, .notSent: "A request waits for you"
        case .finished: "A session finished"
        case .open, .view: "Something happened"
        }
    }
}

public struct NotificationButton: Equatable, Sendable {
    public static let allow = "ALLOW", deny = "DENY", open = "OPEN", reply = "REPLY", answer = "ANSWER_TEXT", retry = "RETRY", choice = "ANSWER_"

    public enum Style: Equatable, Sendable { case plain, destructive, foreground, textInput(placeholder: String) }

    public var id: String
    public var title: String
    public var style: Style
    public var symbol: String
    /// Every button that sends something needs the phone unlocked.
    public var needsUnlock: Bool { style != .foreground }

    public static func option(_ id: String) -> Int? { id.hasPrefix(choice) ? Int(id.dropFirst(choice.count)) : nil }

    static let openButton = NotificationButton(id: open, title: "Open", style: .foreground, symbol: "arrow.up.forward.square")
}

public enum NotificationRules {
    /// Allow in a notification: a request of a session, of low risk, shown whole, on a computer this phone may answer.
    /// A request without a risk level counts as high.
    public static func offersAllow(_ payload: NotificationPayload, canControl: Bool) -> Bool {
        payload.kind == .approval && canControl && payload.content && payload.risk == .low && !payload.isAboutMoney
            && payload.requestId != nil && payload.alertDetail != nil
    }

    public static func category(_ payload: NotificationPayload, canControl: Bool) -> NotificationCategory {
        if let result = payload.result { return result.state == .notSent && result.retry != nil && canControl ? .notSent : .open }
        switch payload.kind {
        case .approval, .browser:
            guard canControl, payload.requestId != nil else { return .view }
            if payload.isAboutMoney { return .payment }
            return offersAllow(payload, canControl: canControl) ? .approvalLow : .approval
        case .question:
            guard canControl else { return .view }
            return payload.requestId != nil && payload.question?.answerable == true ? .question : .open
        case .finished: return canControl && payload.content ? .finished : canControl ? .open : .view
        case .failed, .resolved: return canControl ? .open : .view
        case .message, .delivery, .test: return .view
        }
    }

    /// The buttons a category is registered with: the least any payload of it may offer.
    public static func buttons(_ category: NotificationCategory) -> [NotificationButton] {
        let deny = NotificationButton(id: NotificationButton.deny, title: "Deny", style: .destructive, symbol: "xmark")
        return switch category {
        case .approvalLow: [NotificationButton(id: NotificationButton.allow, title: "Allow once", style: .plain, symbol: "checkmark"), deny, .openButton]
        case .approval: [deny, .openButton]
        case .payment: [NotificationButton(id: NotificationButton.deny, title: "Deny payment", style: .destructive, symbol: "xmark"), .openButton]
        case .question: [NotificationButton(id: NotificationButton.answer, title: "Write your own answer", style: .textInput(placeholder: "Your answer"), symbol: "pencil"), .openButton]
        case .finished: [NotificationButton(id: NotificationButton.reply, title: "Reply", style: .textInput(placeholder: "Your reply"), symbol: "arrowshape.turn.up.left"), .openButton]
        case .open: [.openButton]
        case .notSent: [NotificationButton(id: NotificationButton.retry, title: "Try again", style: .plain, symbol: "arrow.clockwise"), .openButton]
        case .view: []
        }
    }

    /// The buttons of one held notification. Signed out or read only, there are none that answer.
    public static func buttons(_ payload: NotificationPayload, signedIn: Bool, canControl: Bool) -> [NotificationButton] {
        guard signedIn, canControl else { return [] }
        var buttons = buttons(category(payload, canControl: canControl))
        if payload.result == nil, payload.kind == .question, let question = payload.question, question.answerable {
            let choices = question.options.enumerated().map { index, option in
                NotificationButton(id: NotificationButton.choice + String(index), title: HiddenText.line(option.label), style: .plain, symbol: "arrow.turn.down.left")
            }
            if !question.allowCustom { buttons.removeAll { $0.id == NotificationButton.answer } }
            buttons = choices + buttons
        }
        return buttons
    }
}

/// The words of a notification the app posts; a push sender writes the same ones into `aps.alert`.
public enum NotificationText {
    public static let unreadable = (title: "zptah", body: "Open zptah to see what happened.")

    public static func alert(_ payload: NotificationPayload) -> (title: String, body: String) {
        if let result = payload.result { return outcome(payload, result) }
        if payload.kind == .test { return ("zptah", "Test notification") }
        let title = HiddenText.line(payload.chat.title)
        guard payload.content else {
            let place = HiddenText.line(payload.project ?? payload.asker ?? "Session")
            let what = switch payload.kind {
            case .approval, .browser, .question: "Needs your input"
            case .finished: "Finished"
            case .failed: "Failed"
            case .resolved: "Answered"
            case .message, .delivery, .test: "New message"
            }
            return (HiddenText.line(payload.desktopName), "\(place): \(what)")
        }
        let line = { (text: String?) in text.map { HiddenText.plain(HiddenText.segments($0, max: 300)) } }
        switch payload.kind {
        case .approval, .browser:
            let what = line(payload.summary ?? payload.label) ?? "Waiting for your approval"
            let prefix = switch payload.risk {
            case .low?: "Low risk"
            case .medium?: "Medium risk"
            case .high?: "High risk"
            default: "Approve"
            }
            let head = "\(payload.isAboutMoney ? "Payment" : prefix): \(what)"
            return (title, payload.alertDetail.map { "\(head)\n\($0)" } ?? head)
        case .question: return (title, line(payload.question?.prompt) ?? "Has a question for you")
        case .finished: return (title, line(payload.text).map { "Finished. \($0)" } ?? "Finished")
        case .failed: return (title, line(payload.text).map { "Failed. \($0)" } ?? "Failed")
        case .message: return (HiddenText.line(payload.asker ?? payload.chat.title), line(payload.text) ?? "New message")
        case .delivery: return (HiddenText.line(payload.asker ?? "Chief"), "Delivered to " + [title, payload.project.map(HiddenText.line)].compactMap { $0 }.joined(separator: " · "))
        case .resolved: return ("Already answered", "\(title) was answered on \(HiddenText.line(payload.desktopName)).")
        case .test: return ("zptah", "Test notification")
        }
    }

    /// S247, S248, S249, S250.
    static func outcome(_ payload: NotificationPayload, _ result: NotificationPayload.Result) -> (title: String, body: String) {
        let computer = HiddenText.line(payload.desktopName)
        let chat = HiddenText.line(payload.chat.title)
        let step = payload.content ? HiddenText.line(payload.label ?? payload.chat.title) : chat
        let title = result.state.title
        let body = switch result.state {
        case .allowed: "\(step) may run on \(computer)."
        case .denied: "\(step) was not allowed."
        case .paymentDenied: "The payment was not allowed."
        case .answered: result.text.map { HiddenText.plain(HiddenText.segments($0, max: 300)) } ?? "Your answer reached \(computer)."
        case .replied: "\(chat) has your message."
        case .notSent: "\(computer) cannot be reached, so your answer did not leave this phone."
        case .unknown: "It is not known whether \(computer) got your answer. Open zptah to check."
        case .alreadyAnswered: "It was answered or ended on \(computer). Your answer was not used."
        case .tooLate: "The step ended before your answer."
        case .readOnly: "Ask \(computer) for Control to answer."
        case .remoteOff: "Turn on Remote approvals on \(computer)."
        case .stopped: "The instance is stopped, so your reply did not go. It is kept in the chat's message box."
        case .needsComputer: "Read it in zptah or allow it on \(computer). Nothing was sent."
        case .openToAnswer: "This one cannot be answered from here. Open zptah to answer it."
        case .signedOut: "Sign in to answer from this phone."
        case .noAccess: "This phone has no access to \(computer). Nothing was sent."
        case .failed: result.text.map { HiddenText.plain(HiddenText.segments($0, max: 300)) } ?? "\(computer) did not take it."
        }
        return (title, body)
    }
}
