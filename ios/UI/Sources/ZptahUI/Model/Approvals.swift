import Foundation

/// A Mono's browser card (`mono.browserApprovals`). Every text comes from what a web page said: shown as plain text,
/// with hidden characters made visible.
public struct BrowserApproval: Identifiable, Hashable, Sendable {
    public var id: String
    public var chat: ChatRef
    public var asker: String
    public var site: String
    /// The first sentence of the card.
    public var headline: String
    public var lines: [String]
    public var purpose: String?
    /// The computer's words for what kind of step this is ("payment", "credential_entry", ...).
    public var categories: [String]
    /// The computer's labels for its answers.
    public var allowOnce: String
    public var allowConversation: String?
    public var deny: String
    /// False when only the computer may allow it. A card without this field is treated as false.
    public var answerable: Bool
    public var readOnlyReason: String?
    /// Not sent yet; missing or unknown counts as high.
    public var risk: ApprovalRequest.Risk?
    public var needsDesktop = false
    /// Rows the design draws for a card (site, button, item). No computer sends these yet.
    public var facts: [ApprovalRequest.Fact] = []
    /// "$49.00", "every month": not sent yet.
    public var amount: String?
    public var period: String?
    public var waitingBehind = 0

    public init(id: String, chat: ChatRef, asker: String, site: String, headline: String, lines: [String], purpose: String?, categories: [String], allowOnce: String, allowConversation: String?, deny: String, answerable: Bool, readOnlyReason: String?, risk: ApprovalRequest.Risk?) {
        self.id = id
        self.chat = chat
        self.asker = asker
        self.site = site
        self.headline = headline
        self.lines = lines
        self.purpose = purpose
        self.categories = categories
        self.allowOnce = allowOnce
        self.allowConversation = allowConversation
        self.deny = deny
        self.answerable = answerable
        self.readOnlyReason = readOnlyReason
        self.risk = risk
    }

    /// Money, card numbers, bank, wallet and vault steps, from the computer's categories.
    public var isAboutMoney: Bool { risk == .payment || categories.contains { ["payment", "credential_entry", "sensitive_site"].contains($0) } }
    /// Longer than this phone shows: what is not on screen cannot be allowed.
    public var isCut: Bool {
        HiddenText.isCut(headline, max: HiddenText.maxLabel) || HiddenText.isCut(site, max: HiddenText.maxLabel) || ([purpose].compactMap { $0 } + lines).contains { HiddenText.isCut($0) }
    }
    public var isVault: Bool { categories.contains("credential_entry") }
}

/// What happened to an answer, in words for the card.
public enum AnswerState: Hashable, Sendable {
    /// A request that just appeared: its buttons unlock in a moment.
    case new
    case sent
    /// The answer may or may not have arrived.
    case unconfirmed
    /// Someone else answered it first.
    case gone
    case linkLost
    case readOnly
    /// The Allow has to happen on the computer.
    case needsDesktop

    /// Nothing can be answered now: an answer is on its way, may have arrived, or was given elsewhere.
    var locks: Bool { self == .sent || self == .gone || self == .unconfirmed }
}

/// A plan an agent wrote and wants a go for. No computer sends this yet.
public struct PlanRequest: Hashable, Sendable {
    public struct Step: Identifiable, Hashable, Sendable {
        public var id: String
        public var title: String
        public var place: String
        public var files: String
        public init(title: String, place: String, files: String) {
            id = title
            self.title = title
            self.place = place
            self.files = files
        }
    }

    public var chat: ChatRef
    public var title: String
    public var intro: String
    public var steps: [Step]
    public var risks: String
    public var fileCount: Int
    public var access: String

    public init(chat: ChatRef, title: String, intro: String, steps: [Step], risks: String, fileCount: Int, access: String) {
        self.chat = chat
        self.title = title
        self.intro = intro
        self.steps = steps
        self.risks = risks
        self.fileCount = fileCount
        self.access = access
    }
}

/// The steps that run without asking. No computer keeps such a list yet.
public struct AllowedList: Hashable, Sendable {
    public struct Entry: Identifiable, Hashable, Sendable {
        public enum Kind: Hashable, Sendable { case edit, site, command, payment, password }
        public var id: String
        public var kind: Kind
        public var title: String
        public var note: String
        /// What the confirmation asks ("file edits").
        public var subject: String
        public init(id: String, kind: Kind, title: String, note: String, subject: String = "file edits") {
            self.id = id
            self.kind = kind
            self.title = title
            self.note = note
            self.subject = subject
        }
    }

    public struct Group: Identifiable, Hashable, Sendable {
        public var id: String { title }
        public var title: String
        /// The session the group belongs to, which can be opened.
        public var chat: ChatRef?
        public var entries: [Entry]
        /// A word under the group.
        public var note: String?
        public init(title: String, chat: ChatRef? = nil, entries: [Entry], note: String? = nil) {
            self.title = title
            self.chat = chat
            self.entries = entries
            self.note = note
        }
    }

    public var intro: String
    public var groups: [Group]
    public init(intro: String, groups: [Group]) {
        self.intro = intro
        self.groups = groups
    }
}
