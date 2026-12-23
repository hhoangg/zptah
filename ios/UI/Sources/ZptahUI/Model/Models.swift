import SwiftUI

// What the screens show. Plain values: no JSON, no Rust types. A `Backend` fills them, from the link or from samples.

public struct Computer: Hashable, Sendable {
    public enum Status: Hashable, Sendable { case online, reconnecting, offline }

    public var name: String
    public var status: Status
    /// False when this phone may only read.
    public var canControl: Bool

    public init(name: String, status: Status, canControl: Bool) {
        self.name = name
        self.status = status
        self.canControl = canControl
    }
}

/// A conversation: a session, or the one chat of a Mono.
public struct ChatRef: Hashable, Sendable {
    public enum Kind: Hashable, Sendable { case session, mono }
    public var kind: Kind
    public var id: String
    public var title: String

    public init(_ kind: Kind, id: String, title: String) {
        self.kind = kind
        self.id = id
        self.title = title
    }
}

public struct MonoSummary: Identifiable, Hashable, Sendable {
    public enum Activity: Hashable, Sendable { case idle, working, needsYou, unread(Int) }

    public var id: String
    public var name: String
    public var look: MonoLook
    public var line: String
    public var activity: Activity
    public var at: Date?

    public init(id: String, name: String, look: MonoLook, line: String, activity: Activity, at: Date?) {
        self.id = id
        self.name = name
        self.look = look
        self.line = line
        self.activity = activity
        self.at = at
    }

    public var chat: ChatRef { ChatRef(.mono, id: id, title: name) }
}

public struct SessionSummary: Identifiable, Hashable, Sendable {
    public enum Status: Hashable, Sendable { case working, needsYou, done, failed, idle }

    public var id: String
    public var title: String
    public var project: String
    /// The branch, or where it runs ("cloud").
    public var place: String
    public var status: Status
    public var at: Date
    /// How full its context is, once the computer knows.
    public var context: ContextUse?

    public init(id: String, title: String, project: String, place: String, status: Status, at: Date, context: ContextUse? = nil) {
        self.context = context
        self.id = id
        self.title = title
        self.project = project
        self.place = place
        self.status = status
        self.at = at
    }

    public var chat: ChatRef { ChatRef(.session, id: id, title: title) }
    public var subtitle: String { place.isEmpty ? project : "\(project) · \(place)" }
}

public struct SessionFolder: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var sessionIds: [String]

    public init(id: String, name: String, sessionIds: [String]) {
        self.id = id
        self.name = name
        self.sessionIds = sessionIds
    }
}

public struct ApprovalRequest: Identifiable, Hashable, Sendable {
    public enum Kind: Hashable, Sendable {
        case editFiles, command, payment
        /// A saved password asked for on another site.
        case savedPassword
        /// The computer did not say what it is.
        case unknown
    }

    public enum Risk: Hashable, Sendable { case low, medium, high }

    public var id: String
    public var chat: ChatRef
    public var asker: String
    public var kind: Kind
    /// `nil` when the computer sends no risk level, as today.
    public var risk: Risk?
    public var title: String
    public var summary: String
    /// The command, the files, or the page: shown as code.
    public var detail: String
    /// The computer takes no Allow for this one from a phone (a payment, or a text too long to send whole).
    public var desktopOnly: Bool
    public var at: Date?

    public init(id: String, chat: ChatRef, asker: String, kind: Kind, risk: Risk?, title: String, summary: String, detail: String, desktopOnly: Bool = false, at: Date?) {
        self.id = id
        self.chat = chat
        self.asker = asker
        self.kind = kind
        self.risk = risk
        self.title = title
        self.summary = summary
        self.detail = detail
        self.desktopOnly = desktopOnly
        self.at = at
    }
}

public struct QuestionRequest: Identifiable, Hashable, Sendable {
    public struct Option: Identifiable, Hashable, Sendable {
        public var id: String
        public var label: String
        public var detail: String?

        public init(id: String, label: String, detail: String? = nil) {
            self.id = id
            self.label = label
            self.detail = detail
        }
    }

    public struct Question: Identifiable, Hashable, Sendable {
        public var id: String
        public var prompt: String
        public var options: [Option]
        public var allowsSeveral: Bool
        public var allowsOwnAnswer: Bool

        public init(id: String, prompt: String, options: [Option], allowsSeveral: Bool, allowsOwnAnswer: Bool) {
            self.id = id
            self.prompt = prompt
            self.options = options
            self.allowsSeveral = allowsSeveral
            self.allowsOwnAnswer = allowsOwnAnswer
        }
    }

    public var id: String
    public var questions: [Question]

    public init(id: String, questions: [Question]) {
        self.id = id
        self.questions = questions
    }
}

public struct QuestionAnswer: Hashable, Sendable {
    /// Chosen option ids by question id.
    public var choices: [String: [String]]
    /// The user's own words by question id.
    public var own: [String: String]

    public init(choices: [String: [String]] = [:], own: [String: String] = [:]) {
        self.choices = choices
        self.own = own
    }
}

/// One thing that waits for the user.
public enum InboxItem: Identifiable, Hashable, Sendable {
    /// Everything needed to answer is here.
    case approval(ApprovalRequest)
    /// Something waits in a chat: a tap opens it.
    case waiting(Waiting)

    public struct Waiting: Hashable, Sendable {
        public enum Kind: Hashable, Sendable { case approval, question }
        public var kind: Kind
        public var chat: ChatRef
        public var title: String
        public var subtitle: String

        public init(kind: Kind, chat: ChatRef, title: String, subtitle: String) {
            self.kind = kind
            self.chat = chat
            self.title = title
            self.subtitle = subtitle
        }
    }

    public var id: String {
        switch self {
        case .approval(let request): "approval:\(request.id)"
        case .waiting(let waiting): "waiting:\(waiting.chat.kind):\(waiting.chat.id)"
        }
    }

    public var isQuestion: Bool {
        if case .waiting(let waiting) = self { waiting.kind == .question } else { false }
    }
}

/// The values on the Settings page. `nil` means not known: the row is shown without a value, never with a guess.
public struct SettingsSummary: Hashable, Sendable {
    public var computers: Int?
    public var notificationsOn: Bool?
    public var usagePercent: Int?
    public var vaultEntries: Int?
    public var cloudRunning: Int?
    public var devicesToConfirm: Int?
    public var invitesLeft: Int?
    public var staysConnected: Bool?

    public init(computers: Int? = nil, notificationsOn: Bool? = nil, usagePercent: Int? = nil, vaultEntries: Int? = nil, cloudRunning: Int? = nil, devicesToConfirm: Int? = nil, invitesLeft: Int? = nil, staysConnected: Bool? = nil) {
        self.computers = computers
        self.notificationsOn = notificationsOn
        self.usagePercent = usagePercent
        self.vaultEntries = vaultEntries
        self.cloudRunning = cloudRunning
        self.devicesToConfirm = devicesToConfirm
        self.invitesLeft = invitesLeft
        self.staysConnected = staysConnected
    }
}

/// One entry of a chat, top to bottom.
public struct ChatItem: Identifiable, Hashable, Sendable {
    public enum Content: Hashable, Sendable {
        case day(String)
        case user(String)
        case speaker(name: String, look: MonoLook, time: String)
        case text(String)
        /// "Worked for 2m 4s · 12 steps"
        case work(String, running: Bool, detail: ActivityDetail? = nil)
        case live(LiveWork)
        case files([FileNote])
        case notice(String, isError: Bool)
        case approval(ApprovalRequest)
        case question(QuestionRequest)
        case document(DocumentCard)
        case sessions([SessionCardNote])
        /// Replies a Mono suggests; `chosen` once one was sent.
        case choices([String], chosen: String? = nil)
        case visual(VisualCard)
        case fromMono(MonoNote)
        case monoMessages(on: Bool)
        /// "Stopped after 2m 4s"
        case stopped(String)
        case failure(Failure)
        case changes([ChangeRow])
        /// A short line above the parts it is about.
        case caption(String)
    }

    public var id: String
    public var content: Content

    public init(id: String, _ content: Content) {
        self.id = id
        self.content = content
    }
}

public struct FileNote: Hashable, Sendable {
    public var name: String
    public var note: String

    public init(name: String, note: String) {
        self.name = name
        self.note = note
    }
}
