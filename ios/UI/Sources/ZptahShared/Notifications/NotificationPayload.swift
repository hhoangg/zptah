import Foundation
import ZptahUI

/// What a notification says, under the key `zptah` of its `userInfo`. A local notification of the app and a push of a
/// later sender use the same shape; see "Notifications, actions and Live Activities" in ios/README.md.
///
/// Untrusted: it is parsed field by field, ids are limited to a safe alphabet, texts are cut, and nothing in it is a
/// URL or a route. What a tap or a button does follows from these fields and is checked again against the computer.
public struct NotificationPayload: Equatable, Sendable {
    public static let key = "zptah"
    public static let version = 1
    /// More than this of a request is not shown in a held notification, so it cannot be allowed there.
    public static let maxShownDetail = 400
    public static let maxShownLines = 10
    /// What of a question a notification carries whole. A longer one is answered in the app.
    public static let maxPrompt = 600, maxOptionLabel = 100, maxOptions = 6
    /// A question or option id is the computer's own text (often the whole prompt or label): only compared and sent back.
    public static let maxOpaqueId = 4000

    public enum Kind: String, Sendable {
        case approval, question, finished, failed, message, delivery, browser, test
        /// Answered elsewhere: replaces the request it names.
        case resolved
    }

    public struct Option: Equatable, Sendable {
        public var id: String
        public var label: String
        public init(id: String, label: String) { self.id = id; self.label = label }
    }

    public struct Question: Equatable, Sendable {
        public var id: String
        public var prompt: String
        public var options: [Option]
        public var allowCustom: Bool
        public var multiSelect: Bool
        /// How many questions the request has; only a single one is answered from a notification.
        public var count: Int
        /// Some choice of the computer could not be carried.
        public var partial: Bool
        public init(id: String, prompt: String, options: [Option], allowCustom: Bool, multiSelect: Bool = false, count: Int = 1, partial: Bool = false) {
            self.id = id; self.prompt = prompt; self.options = options; self.allowCustom = allowCustom; self.multiSelect = multiSelect; self.count = count; self.partial = partial
        }
        /// Only when everything asked and offered is shown whole.
        public var answerable: Bool {
            count == 1 && !multiSelect && !partial && (allowCustom || !options.isEmpty) && prompt.utf16.count <= NotificationPayload.maxPrompt
                && options.count <= NotificationPayload.maxOptions && options.allSatisfy { $0.label.utf16.count <= NotificationPayload.maxOptionLabel }
        }
    }

    /// What happened to an answer given from the notification, for the notification that replaces the request.
    public struct Result: Equatable, Sendable {
        public var state: NotificationOutcome
        /// The button to offer again; only after an answer that certainly did not leave the phone.
        public var retry: String?
        public var text: String?
        /// The command id "Try again" sends under.
        public var command: String?
        public init(state: NotificationOutcome, retry: String? = nil, text: String? = nil, command: String? = nil) {
            self.state = state; self.retry = retry; self.text = text; self.command = command
        }
    }

    public var kind: Kind
    public var desktopId: String
    public var desktopName: String
    public var chat: ChatRef
    /// The approval's request id, a browser card's id, or a question's number.
    public var requestId: String?
    public var risk: ApprovalRequest.Risk?
    /// Money, card numbers, bank, wallet and vault steps.
    public var money = false
    /// False when "Message content" is off on the computer: no request, question or message text is here.
    public var content = true
    public var asker: String?
    public var project: String?
    public var label: String?
    public var summary: String?
    public var detail: String?
    public var truncated = false
    public var question: Question?
    public var text: String?
    /// Milliseconds since 1970.
    public var at: Double?
    public var result: Result?

    public init(kind: Kind, desktopId: String, desktopName: String, chat: ChatRef) {
        self.kind = kind
        self.desktopId = desktopId
        self.desktopName = desktopName
        self.chat = chat
    }

    public var date: Date? { at.map { Date(timeIntervalSince1970: $0 / 1000) } }

    /// The computer's id of the conversation (`CHIEF_CONVERSATION_ID` for the Chief).
    public var conversationId: String { chat.kind == .mono && !chat.isChief ? "mono:\(chat.id)" : chat.id }

    public var isAboutMoney: Bool { money || risk == .payment }

    /// Whether all of the request fits in the held notification.
    public var showsAllOfIt: Bool {
        guard let detail, let label else { return false }
        return !truncated && detail.utf16.count <= Self.maxShownDetail && detail.split(separator: "\n", omittingEmptySubsequences: false).count <= Self.maxShownLines
            && !HiddenText.isCut(label, max: HiddenText.maxLabel) && !HiddenText.isCut(summary ?? "", max: HiddenText.maxLabel)
    }

    /// The whole request as the alert itself words it, for a request that may be allowed from the notification. The
    /// held view can be missing (the IPA without extensions, a watch), so the alert has to show what Allow runs.
    public var alertDetail: String? {
        guard kind == .approval, content, risk == .low, !isAboutMoney, showsAllOfIt, let detail else { return nil }
        return HiddenText.plain(HiddenText.inCodeOrder(HiddenText.segments(detail)))
    }

    static func safeId(_ value: Any?) -> String? {
        guard let id = value as? String, !id.isEmpty, id.count <= 256,
              id.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "-_:.".contains($0)) }) else { return nil }
        return id
    }

    private static func opaqueId(_ value: Any?) -> String? {
        guard let id = value as? String, !id.isEmpty, id.utf16.count <= maxOpaqueId else { return nil }
        return id
    }

    static func text(_ value: Any?, _ max: Int = HiddenText.maxLabel) -> String? {
        guard let value = value as? String, !value.isEmpty else { return nil }
        // One more than the limit is kept, so that "was cut" can still be told.
        return value.utf16.count > max + 1 ? String(decoding: Array(value.utf16.prefix(max + 1)), as: UTF16.self) : value
    }

    /// `nil` for anything this app does not understand: a tap then opens the notification settings.
    public static func parse(_ userInfo: [AnyHashable: Any]) -> NotificationPayload? {
        guard let json = userInfo[key] as? [String: Any], json["v"] as? Int == version,
              let kind = (json["kind"] as? String).flatMap(Kind.init),
              let desktop = json["desktop"] as? [String: Any], let desktopId = safeId(desktop["id"]),
              let chat = json["chat"] as? [String: Any], let chatId = safeId(chat["id"]),
              let target = chat["target"] as? String, target == "session" || target == "mono" else { return nil }
        let ref = ChatRef(target == "mono" ? .mono : .session, id: chatId, title: text(chat["title"]) ?? (target == "mono" ? "Mono" : "Session"))
        var payload = NotificationPayload(kind: kind, desktopId: desktopId, desktopName: text(desktop["name"], 100) ?? "Computer", chat: ref)
        if let number = json["requestId"] as? Int { payload.requestId = String(number) } else { payload.requestId = safeId(json["requestId"]) }
        payload.risk = ApprovalRequest.Risk.wire(json["risk"])
        payload.money = json["money"] as? Bool == true
        payload.content = json["content"] as? Bool != false
        payload.asker = text(json["asker"], 100)
        payload.project = text(json["project"], 100)
        payload.at = (json["at"] as? NSNumber)?.doubleValue
        // With content off the rest must not be there, and is not read if it is.
        guard payload.content else { payload.result = parseResult(json["result"]); return payload }
        payload.label = text(json["label"])
        payload.summary = text(json["summary"])
        payload.detail = text(json["detail"], HiddenText.maxDetail)
        payload.truncated = json["truncated"] as? Bool == true
        payload.text = text(json["text"], 1000)
        if let q = json["question"] as? [String: Any], let id = opaqueId(q["id"]), let prompt = text(q["prompt"], maxPrompt) {
            let offered = q["options"] as? [Any] ?? []
            // One more than fits is kept, so that "too many" can still be told.
            let options = offered.prefix(maxOptions + 1).compactMap { value -> Option? in
                guard let o = value as? [String: Any], let oid = opaqueId(o["id"]), let label = text(o["label"], maxOptionLabel) else { return nil }
                return Option(id: oid, label: label)
            }
            payload.question = Question(id: id, prompt: prompt, options: options, allowCustom: q["allowCustom"] as? Bool == true,
                                        multiSelect: q["multiSelect"] as? Bool == true, count: q["count"] as? Int ?? 1,
                                        partial: q["partial"] as? Bool == true || options.count < min(offered.count, maxOptions + 1))
        }
        payload.result = parseResult(json["result"])
        return payload
    }

    private static func parseResult(_ value: Any?) -> Result? {
        guard let json = value as? [String: Any], let state = (json["state"] as? String).flatMap(NotificationOutcome.init) else { return nil }
        return Result(state: state, retry: safeId(json["retry"]), text: text(json["text"], 1000), command: safeId(json["command"]))
    }

    /// The same shape back, for the app's own notifications.
    public var userInfo: [AnyHashable: Any] {
        var json: [String: Any] = [
            "v": Self.version, "kind": kind.rawValue, "desktop": ["id": desktopId, "name": desktopName],
            "chat": ["target": chat.kind == .mono ? "mono" : "session", "id": chat.id, "title": chat.title],
        ]
        json["requestId"] = requestId
        if let risk { json["risk"] = risk.notificationName }
        if money { json["money"] = true }
        if !content { json["content"] = false }
        json["asker"] = asker
        json["project"] = project
        json["at"] = at
        if content {
            json["label"] = label
            json["summary"] = summary
            json["detail"] = detail
            if truncated { json["truncated"] = true }
            json["text"] = text
            if let question {
                json["question"] = [
                    "id": question.id, "prompt": question.prompt, "options": question.options.map { ["id": $0.id, "label": $0.label] },
                    "allowCustom": question.allowCustom, "multiSelect": question.multiSelect, "count": question.count, "partial": question.partial,
                ] as [String: Any]
            }
        }
        if let result {
            var r: [String: Any] = ["state": result.state.rawValue]
            r["retry"] = result.retry
            r["text"] = result.text
            r["command"] = result.command
            json["result"] = r
        }
        return [Self.key: json]
    }
}

extension ApprovalRequest.Risk {
    var notificationName: String {
        switch self {
        case .low: "low"
        case .medium: "medium"
        case .high: "high"
        case .payment: "payment"
        }
    }
}
