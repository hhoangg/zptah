import SwiftUI

// What the screens show. Plain values: no JSON, no Rust types. A `Backend` fills them, from the link or from samples.

public struct Computer: Hashable, Sendable {
    public enum Status: Hashable, Sendable {
        case online, reconnecting, offline
        /// The first connection, before anything arrived.
        case connecting
        /// This phone cannot reach the relay.
        case noRelay
    }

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
    public var projectId = ""
    /// Set when the session works in another worktree than the project's folder.
    public var worktreePath: String?
    public var branch = ""
    /// Where its files and changes are read.
    public var projectRef: ProjectRef { ProjectRef(projectId: projectId, worktreePath: worktreePath, name: project, branch: branch, cloud: isCloud) }
    /// The agent it runs on: "claude", "codex", …
    public var agent: String?
    /// "sandbox" or "codespace" for a session that runs in the cloud.
    public var cloudKind: String?
    public var isCloud: Bool { cloudKind != nil }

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
    public var projectId = ""
    /// How many it holds when not all of them are loaded; `nil` counts the ones shown.
    public var total: Int?

    public init(id: String, name: String, sessionIds: [String], projectId: String = "") {
        self.projectId = projectId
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

    public enum Risk: Hashable, Sendable {
        case low, medium, high, payment

        /// The optional `risk` of the computer. `nil` when it sends none; a word this app does not know is high.
        public static func wire(_ value: Any?) -> Risk? {
            guard let value else { return nil }
            switch value as? String {
            case "low": return .low
            case "medium": return .medium
            case "payment": return .payment
            default: return .high
            }
        }
    }

    /// One row of what else is known about the request: "Branch — main, default".
    public struct Fact: Hashable, Sendable {
        public var icon: String
        public var title: String
        public var value: String
        public var opens: Bool

        public init(icon: String, title: String, value: String, opens: Bool = false) {
            self.icon = icon
            self.title = title
            self.value = value
            self.opens = opens
        }
    }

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
    /// The computer offers to keep this answer for later requests. No computer sends this over the link yet.
    public var canRemember = false
    /// The computer cut the text: what is shown is only its start.
    public var truncated = false
    /// Not all of the request is on screen, whoever cut it.
    public var isCut: Bool { truncated || HiddenText.isCut(detail) || HiddenText.isCut(title, max: HiddenText.maxLabel) }
    /// The length of the whole text, when known.
    public var totalCharacters: Int?
    /// The computer answered `needs_desktop` to an Allow: it has to be allowed there.
    public var needsDesktop = false
    /// Why the agent asks, in its own words. No computer sends this yet.
    public var why: String?
    public var irreversible = false
    public var facts: [Fact] = []
    /// The project, under the title of the page.
    public var project: String?

    public init(id: String, chat: ChatRef, asker: String, kind: Kind, risk: Risk?, title: String, summary: String, detail: String, desktopOnly: Bool = false, canRemember: Bool = false, at: Date?) {
        self.id = id
        self.chat = chat
        self.asker = asker
        self.kind = kind
        self.risk = risk
        self.title = title
        self.summary = summary
        self.detail = detail
        self.desktopOnly = desktopOnly
        self.canRemember = canRemember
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
        /// A short name, such as "Login flow".
        public var header: String?

        public init(id: String, prompt: String, options: [Option], allowsSeveral: Bool, allowsOwnAnswer: Bool, header: String? = nil) {
            self.header = header
            self.id = id
            self.prompt = prompt
            self.options = options
            self.allowsSeveral = allowsSeveral
            self.allowsOwnAnswer = allowsOwnAnswer
        }
    }

    public var id: String
    public var questions: [Question]
    /// When the agent carries on without an answer, if it would.
    public var deadline: Date?

    public init(id: String, questions: [Question], deadline: Date? = nil) {
        self.id = id
        self.questions = questions
        self.deadline = deadline
    }
}

/// Where the user is in a question, shared by the card in the chat and the question's page.
public struct QuestionDraft: Hashable, Sendable {
    public var requestId: String
    public var page = 0
    public var answer = QuestionAnswer()

    public init(requestId: String, page: Int = 0, answer: QuestionAnswer = QuestionAnswer()) {
        self.requestId = requestId
        self.page = page
        self.answer = answer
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
public extension InboxItem {
    /// The chat it waits in.
    var chat: ChatRef {
        switch self {
        case .approval(let request): request.chat
        case .waiting(let waiting): waiting.chat
        }
    }
}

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
        /// The chat's last change, when the computer says.
        public var at: Date?

        public init(kind: Kind, chat: ChatRef, title: String, subtitle: String, at: Date? = nil) {
            self.kind = kind
            self.chat = chat
            self.title = title
            self.subtitle = subtitle
            self.at = at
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
        case browser(BrowserApproval)
        /// File edits were allowed for the session from this phone, at this time.
        case editsAllowed(String)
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
