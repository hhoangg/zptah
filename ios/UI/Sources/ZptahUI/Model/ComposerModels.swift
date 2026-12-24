import Foundation

// MARK: Attachments

/// A file or photo held in the composer until it is sent.
public struct ComposerAttachment: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var mimeType: String
    public var data: Data

    public init(id: String = UUID().uuidString, name: String, mimeType: String, data: Data = Data()) {
        self.id = id
        self.name = name
        self.mimeType = mimeType
        self.data = data
    }

    public var isImage: Bool { mimeType.hasPrefix("image/") }
    /// What it weighs on the wire.
    public var encodedSize: Int { (data.count + 2) / 3 * 4 }
}

/// Something that could not be done while the message was being made.
public struct ComposerNotice: Identifiable, Hashable, Sendable {
    public enum Kind: Hashable, Sendable { case tooMany, tooLarge, photos, camera, microphone, unreadable, dictation }

    public var kind: Kind
    public var title: String
    public var message: String
    public var id: String { "\(kind)/\(title)" }
    /// The fix is a permission in the Settings app.
    public var opensSettings: Bool { kind == .photos || kind == .camera || kind == .microphone }
    var isError: Bool { kind == .tooLarge || kind == .unreadable }

    public init(kind: Kind, title: String, message: String) {
        self.kind = kind
        self.title = title
        self.message = message
    }

    public static let microphone = ComposerNotice(kind: .microphone, title: "The microphone is off", message: "Allow it in Settings to dictate.")
    public static let camera = ComposerNotice(kind: .camera, title: "zptah cannot use the camera", message: "Allow it in Settings.")
    public static let photos = ComposerNotice(kind: .photos, title: "zptah cannot open your photos", message: "Allow it in Settings.")
}

/// The limits of one message (web/app/src/features/composer/attachments.ts).
public enum AttachmentRules {
    public static let maxFiles = 10
    /// The relay takes 8 MiB per request; the message around the files needs some of it.
    public static let maxEncodedBytes = 8 * 1024 * 1024 - 256 * 1024
    public static let maxImageSide = 2048.0
    /// A photo already this small in a format every provider reads is sent as picked.
    public static let maxAsIsBytes = 3 * 512 * 1024

    public static func add(_ new: [ComposerAttachment], to held: [ComposerAttachment]) -> (attachments: [ComposerAttachment], notices: [ComposerNotice]) {
        var result = held
        var notices: [ComposerNotice] = []
        var left = 0
        var size = held.reduce(0) { $0 + $1.encodedSize }
        for file in new {
            if result.count >= maxFiles {
                left += 1
            } else if size + file.encodedSize > maxEncodedBytes {
                notices.append(ComposerNotice(kind: .tooLarge, title: "\(file.name) is too large", message: "One message can carry about 6 MB."))
            } else {
                size += file.encodedSize
                result.append(file)
            }
        }
        if left > 0 {
            notices.insert(ComposerNotice(kind: .tooMany, title: "Only \(maxFiles) files per message", message: left == 1 ? "1 file was left out." : "\(left) files were left out."), at: 0)
        }
        return (result, notices)
    }

    /// The size a picture is sent at: the longer side at most 2048.
    public static func scaled(width: Double, height: Double) -> (width: Double, height: Double) {
        let factor = min(1, maxImageSide / max(width, height, 1))
        return ((width * factor).rounded(), (height * factor).rounded())
    }
}

// MARK: Sending

public struct OutgoingMessage: Sendable {
    public var text: String
    public var attachments: [ComposerAttachment]
    /// The user agreed to start a stopped cloud instance, which bills.
    public var wake: Bool

    public init(text: String, attachments: [ComposerAttachment] = [], wake: Bool = false) {
        self.text = text
        self.attachments = attachments
        self.wake = wake
    }
}

/// The computer refused a request. `code` is the protocol's `DesktopErrorCode`.
public struct SendRefused: LocalizedError, Hashable, Sendable {
    public var code: String
    public var message: String
    public var errorDescription: String? { message }

    public init(code: String, message: String = "") {
        self.code = code
        self.message = message
    }
}

/// Why a message did not go, in words (web/app/src/features/composer/sendErrors.ts).
public struct SendProblem: Identifiable, Hashable, Sendable {
    public enum Cause: Hashable, Sendable { case busy, notShared, sendingOff, tooLarge, cloud, access, update, unconfirmed, other }

    public var cause: Cause
    public var title: String
    public var message: String
    public var id: String { title + message }
    var isError: Bool { cause == .tooLarge }

    public init(cause: Cause, title: String, message: String) {
        self.cause = cause
        self.title = title
        self.message = message
    }

    public static func of(_ code: String, computer: String, message: String = "") -> SendProblem {
        func problem(_ cause: Cause, _ title: String, _ text: String) -> SendProblem { SendProblem(cause: cause, title: title, message: text) }
        return switch code {
        case "busy": problem(.busy, "\(computer) is busy", "Try again in a moment.")
        case "not_selected": problem(.notShared, "This project is not shared", "Choose it in Settings for this phone.")
        case "disabled": problem(.sendingOff, "Sending is off on \(computer)", "Turn it on in its settings.")
        case "too_large": problem(.tooLarge, "The message is too large", "Shorten it or attach a file.")
        case "starting": problem(.cloud, "The instance is still starting", "Try again in a moment.")
        case "auto_stopping": problem(.cloud, "The instance is stopping", "Wait until it stops, then send again to wake it.")
        case "instance_busy": problem(.cloud, "The instance is busy", "Try again in a moment.")
        case "wake_required": problem(.cloud, "The instance is stopped", "Send again and confirm the wake-up.")
        case "read_only": problem(.access, "This phone can read, not send", "Confirm control on \(computer).")
        case "forbidden": problem(.access, "This phone may not send here", "Check its access on \(computer).")
        case "revoked": problem(.access, "This phone was removed", "Pair it with \(computer) again.")
        case "path_denied": problem(.access, "This phone may not use that path", "Choose a file in a shared project.")
        case "unsupported": problem(.update, "Update zptah on \(computer)", "It cannot take this message yet.")
        case "unsupported_target": problem(.update, "This session cannot take messages", "Answer it on \(computer).")
        case "timeout": problem(.unconfirmed, "\(computer) did not confirm it", "Trying again does not send it twice.")
        case "not_found": problem(.other, "This chat is gone", "It could not be found on \(computer).")
        default: problem(.other, "The message could not be sent", message.isEmpty ? "Try again." : message)
        }
    }
}

/// A message that stayed on the phone.
public struct UnsentMessage: Hashable, Sendable {
    public var text: String
    public var attachments: [ComposerAttachment]
    /// Normally one. Only the sample lists several.
    public var problems: [SendProblem]
    /// What the last try asked for besides the words, so that "Try again" after a lost answer repeats it.
    public var wake = false
    public var command: String?
    /// A try lost its answer: the computer may have the message, under the id of that very request.
    public var lost = false
    /// It may be in the chat although no answer was lost.
    var doubt = false
    /// Not to be dropped because another message went.
    var kept = false
    /// The user's items the chat had at the first try, to see it arrive later.
    var before: Set<String>?
    /// The answer was lost, not the message: the computer may have it.
    public var mayHaveArrived: Bool { lost || doubt || problems.contains { $0.cause == .unconfirmed } }
    var mayStillShow: Bool { kept || mayHaveArrived }

    public init(text: String, attachments: [ComposerAttachment] = [], problems: [SendProblem]) {
        self.text = text
        self.attachments = attachments
        self.problems = problems
    }
}

/// Sending would start a stopped cloud instance, which bills until it stops. Asked every time.
public struct WakeRequest: Identifiable, Hashable, Sendable {
    public enum Action: Hashable, Sendable {
        case send(text: String, attachments: [ComposerAttachment])
        case resume(atReset: Bool)
    }

    public var action: Action
    public var instance: String
    /// "About $0.36/hour", only when the computer says it.
    public var price: String?
    public var id: String { "wake" }

    public init(action: Action, instance: String, price: String? = nil) {
        self.action = action
        self.instance = instance
        self.price = price
    }
}

/// A message held until the current turn ends.
public struct QueuedMessage: Identifiable, Hashable, Sendable {
    public var id: String
    public var text: String

    public init(id: String, text: String) {
        self.id = id
        self.text = text
    }
}

// MARK: Models, accounts, commands

public struct ModelCatalog: Hashable, Sendable {
    public struct Model: Identifiable, Hashable, Sendable {
        public var id: String
        public var harness: String
        public var name: String
        public var note: String?
        public var provider: String?
        /// The effort levels, and the id of the setting that holds them.
        public var effortKey: String?
        public var efforts: [Choice]
        public var defaultEffort: String?
        /// The id of the fast mode toggle, if the model has one.
        public var fastKey: String?

        public init(id: String, harness: String, name: String, note: String? = nil, provider: String? = nil, effortKey: String? = nil, efforts: [Choice] = [], defaultEffort: String? = nil, fastKey: String? = nil) {
            self.id = id
            self.harness = harness
            self.name = name
            self.note = note
            self.provider = provider
            self.effortKey = effortKey
            self.efforts = efforts
            self.defaultEffort = defaultEffort
            self.fastKey = fastKey
        }
    }

    public struct Choice: Identifiable, Hashable, Sendable {
        public var id: String
        public var label: String
        public var hint: String

        public init(id: String, label: String, hint: String = "") {
            self.id = id
            self.label = label
            self.hint = hint
        }
    }

    public struct Account: Identifiable, Hashable, Sendable {
        public var id: String
        public var provider: String
        public var label: String

        public init(id: String, provider: String, label: String) {
            self.id = id
            self.provider = provider
            self.label = label
        }
    }

    public var models: [Model]
    public var accounts: [Account]
    /// What the computer lets a phone choose. Full access is never one of them.
    public var accessModes: [Choice]
    public var harness: String
    public var model: String
    public var settings: [String: String]
    public var access: String
    public var account: String?

    public init(models: [Model], accounts: [Account] = [], accessModes: [Choice] = [], harness: String, model: String, settings: [String: String] = [:], access: String, account: String? = nil) {
        self.models = models
        self.accounts = accounts
        self.accessModes = accessModes.filter { $0.id != "full-access" }
        self.harness = harness
        self.model = model
        self.settings = settings
        self.access = access
        self.account = account
    }

    public var current: Model? { models.first { $0.id == model } }
    public var effort: String? { current.flatMap { model in model.effortKey.flatMap { settings[$0] } ?? model.defaultEffort } }
    public var fast: Bool { current?.fastKey.map { settings[$0] == "true" || settings[$0] == "on" } ?? false }
    /// Accounts that can run the current model.
    public var usableAccounts: [Account] {
        guard let provider = current?.provider ?? Self.provider(of: harness) else { return [] }
        return accounts.filter { $0.provider == provider }
    }
    public static func provider(of harness: String) -> String? {
        harness.hasPrefix("claude") ? "claude" : harness.hasPrefix("codex") ? "codex" : nil
    }

    /// "Sonnet 5.6 · High"
    public var modelLabel: String {
        let effort = current?.efforts.first { $0.id == self.effort }?.label
        return [current?.name ?? model, effort].compactMap { $0 }.joined(separator: " · ")
    }

    public var accessLabel: String { Self.accessLabel(access) }

    public static func accessLabel(_ mode: String) -> String {
        switch mode {
        case "supervised": "Supervised"
        case "auto-accept-edits": "Accept edits"
        case "auto": "Auto"
        case "full-access": "Full access"
        default: mode
        }
    }
}

public struct AccountUsage: Hashable, Sendable {
    /// Of the meter closest to its end, 0 to 100.
    public var usedPercent: Int
    /// "Resets 3:16 PM"
    public var reset: String

    public init(usedPercent: Int, reset: String) {
        self.usedPercent = usedPercent
        self.reset = reset
    }
}

/// One change to what a chat runs with.
public enum SessionChange: Hashable, Sendable {
    case model(id: String, harness: String)
    case setting(key: String, value: String)
    case access(String)
    case account(String)
    case compactWindow(String)
}

public struct SlashItem: Identifiable, Hashable, Sendable {
    public var id: String
    public var isSkill: Bool
    public var label: String
    public var detail: String
    /// Changes how the next message is sent.
    public var isMode: Bool
    public var active: Bool
    public var available: Bool
    public var reason: String?

    public init(id: String, isSkill: Bool = false, label: String, detail: String, isMode: Bool = false, active: Bool = false, available: Bool = true, reason: String? = nil) {
        self.id = id
        self.isSkill = isSkill
        self.label = label
        self.detail = detail
        self.isMode = isMode
        self.active = active
        self.available = available
        self.reason = reason
    }
}

/// How full a session's context is (web/app/src/features/composer/contextMeter.ts).
public struct ContextUse: Hashable, Sendable {
    public var used: Int
    public var window: Int
    /// Where the harness compacts; the window when it has no earlier point.
    public var threshold: Int
    /// "standard" or "full"; `nil` when the harness takes no choice.
    public var compactWindow: String?

    public init(used: Int, window: Int, threshold: Int? = nil, compactWindow: String? = nil) {
        self.used = used
        self.window = window
        self.threshold = threshold.map { min($0, window) } ?? window
        self.compactWindow = compactWindow
    }

    public var ratio: Double { min(1, max(0, Double(used) / Double(max(1, threshold)))) }
    public var percent: Int { Int((ratio * 100).rounded()) }
    public var fill: Double { min(1, max(0, Double(used) / Double(max(1, window)))) }

    public var hint: String? {
        if ratio >= 0.8 { "Close to the point where this conversation is compacted. Compact it now, or start a new session with a summary." }
        else if ratio < 0.6 { "Plenty of room left." }
        else { nil }
    }

    /// The desktop's `format_tokens`: 351000 is "351K", 1500000 is "1.5M".
    public static func tokens(_ count: Int) -> String {
        let (value, suffix): (Double, String) = count >= 1_000_000 ? (Double(count) / 1_000_000, "M") : count >= 1000 ? (Double(count) / 1000, "K") : (Double(max(0, count)), "")
        if suffix.isEmpty { return "\(Int(value))" }
        var text = String(format: value < 10 ? "%.1f" : "%.0f", value)
        if text.hasSuffix(".0") { text.removeLast(2) }
        return text + suffix
    }
}

/// The turn stopped on a provider's usage limit; the conversation is kept.
public struct UsageLimit: Hashable, Sendable {
    public var token: String
    public var resetsAt: Date?
    public var resetLabel: String
    public var resumeAtReset: Bool
    public var canResume: Bool
    public var canAutoResume: Bool

    public init(token: String, resetsAt: Date? = nil, resetLabel: String = "", resumeAtReset: Bool = false, canResume: Bool = false, canAutoResume: Bool = true) {
        self.token = token
        self.resetsAt = resetsAt
        self.resetLabel = resetLabel
        self.resumeAtReset = resumeAtReset
        self.canResume = canResume
        self.canAutoResume = canAutoResume
    }

    public func message(now: Date) -> String {
        var text = "Your conversation is saved."
        guard let resetsAt, resetsAt > now else { return resetLabel.isEmpty ? text : "\(text) \(resetLabel)." }
        let minutes = max(1, Int((resetsAt.timeIntervalSince(now) / 60).rounded()))
        let left = minutes >= 1440 ? "\(minutes / 1440)d \(minutes % 1440 / 60)h" : minutes >= 60 ? "\(minutes / 60)h \(minutes % 60)m" : "\(minutes)m"
        text += " Resets at \(resetsAt.formatted(date: .omitted, time: .shortened)), in \(left)."
        return text
    }
}

// MARK: Dictation

/// What is heard while the microphone is on. The words go into the message box; nothing is sent.
public struct DictationState: Hashable, Sendable {
    public var text: String
    public var seconds: Int
    /// The latest levels, 0 to 1, oldest first.
    public var levels: [Double]

    public init(text: String = "", seconds: Int = 0, levels: [Double] = []) {
        self.text = text
        self.seconds = seconds
        self.levels = levels
    }

    /// The box's words with the heard ones after them.
    public static func append(_ heard: String, to draft: String) -> String {
        let heard = heard.trimmingCharacters(in: .whitespacesAndNewlines)
        if heard.isEmpty { return draft }
        if draft.isEmpty { return heard }
        return draft.hasSuffix(" ") || draft.hasSuffix("\n") ? draft + heard : draft + " " + heard
    }
}
