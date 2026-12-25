import SwiftUI

/// The Chief: a Mono that proposes commands for coding sessions, which the owner sends from a card.
public enum Chief {
    /// The id of the Chief and of its conversation. Mono ids are generated, so none equals it.
    public static let id = "chief"
}

extension ChatRef {
    public var isChief: Bool { kind == .mono && id == Chief.id }
}

public struct ChiefProposal: Identifiable, Hashable, Sendable {
    public var id: String
    /// The Mono that takes it; `nil` when it goes straight to a session.
    public var via: String?
    public var startsSession: Bool
    public var sessionNumber: Int?
    public var sessionTitle: String
    public var project: String
    public var instruction: String
    /// What the card warns about while it waits, or why it did not go out.
    public var note: String?
    /// The desktop's word for where it is: `awaitingOwner`, `sent`, …
    public var state: String
    public var open: Bool
    /// For another desktop of the account: sent, edited and cancelled there only.
    public var remote: Bool

    public init(id: String, via: String?, startsSession: Bool = false, sessionNumber: Int? = nil, sessionTitle: String = "", project: String,
                instruction: String, note: String? = nil, state: String, open: Bool = false, remote: Bool = false) {
        self.id = id
        self.via = via
        self.startsSession = startsSession
        self.sessionNumber = sessionNumber
        self.sessionTitle = sessionTitle
        self.project = project
        self.instruction = instruction
        self.note = note
        self.state = state
        self.open = open
        self.remote = remote
    }

    private var session: String {
        let title = [sessionNumber.map { "#\($0)" }, sessionTitle.isEmpty ? nil : sessionTitle].compactMap { $0 }.joined(separator: " ")
        return title.isEmpty ? "a session" : title
    }

    /// The line over a card in the list of commands: who takes it, and where.
    public var route: String {
        let who = via ?? "Directly"
        return "\(who) → \(startsSession ? "new session" : session) · \(project)"
    }

    /// The line over a card in the Chief's chat: from the Chief to whoever takes it.
    public func route(from chief: String) -> String {
        "\(chief) → \(startsSession ? "new session" : via ?? session) · \(project)"
    }
}

/// `chief.proposals`, newest first.
public struct ChiefCommands: Hashable, Sendable {
    public var proposals: [ChiefProposal]
    public var openCount: Int
    /// The computer's "Send from the web" switch: off unless the owner turned it on there.
    public var allowsSend: Bool

    public init(proposals: [ChiefProposal] = [], openCount: Int = 0, allowsSend: Bool = false) {
        self.proposals = proposals
        self.openCount = openCount
        self.allowsSend = allowsSend
    }
}

public enum ChiefCommandAction: Hashable, Sendable {
    /// `instruction` is the new text when it was changed before sending.
    case send(instruction: String?)
    case edit(String)
    case cancel
}

public struct ChiefProfile: Hashable, Sendable {
    public var name: String
    public var look: MonoLook
    public var status: String
    public var allowsSend: Bool
    public var tellsWhenDelivered: Bool
    /// What runs it: an account or an agent, as the computer words it.
    public var runsWithTitle: String
    public var runsWith: String
    /// `nil` is the app's default.
    public var model: String?

    public init(name: String, look: MonoLook, status: String = "Idle", allowsSend: Bool = false, tellsWhenDelivered: Bool = false,
                runsWithTitle: String = "Agent", runsWith: String = "", model: String? = nil) {
        self.name = name
        self.look = look
        self.status = status
        self.allowsSend = allowsSend
        self.tellsWhenDelivered = tellsWhenDelivered
        self.runsWithTitle = runsWithTitle
        self.runsWith = runsWith
        self.model = model
    }
}

/// What `chief.update` may change from a phone. Never whether the Chief is on, what runs it or whether it may send.
public enum ChiefChange: Hashable, Sendable {
    case name(String)
    case look(MonoLook)
    case model(String?)
    case tellsWhenDelivered(Bool)
}

/// One linked machine, as the primary desktop last read it. All its text comes from that machine and is shown as text.
public struct ChiefMachine: Identifiable, Hashable, Sendable {
    public enum Tone: Hashable, Sendable { case good, neutral, warning, bad }
    public struct RemoteMono: Identifiable, Hashable, Sendable {
        public var id: String
        public var name: String
        public var line: String
        public var working: Bool
        /// The computer sends no look for another machine's Mono.
        public var look: MonoLook?
        public var age: String?
        public init(id: String, name: String, line: String, working: Bool, look: MonoLook? = nil, age: String? = nil) {
            self.id = id
            self.name = name
            self.line = line
            self.working = working
            self.look = look
            self.age = age
        }
    }
    public struct Session: Identifiable, Hashable, Sendable {
        public var id: String
        public var title: String
        public var place: String
        public var busy: Bool
        public var age: String
        public init(id: String, title: String, place: String, busy: Bool, age: String) {
            self.id = id
            self.title = title
            self.place = place
            self.busy = busy
            self.age = age
        }
    }

    public var id: String
    public var name: String
    public var isServer: Bool
    public var note: String
    public var state: String
    public var tone: Tone
    public var monos: [RemoteMono]
    public var sessions: [Session]

    public init(id: String, name: String, isServer: Bool = false, note: String, state: String, tone: Tone, monos: [RemoteMono] = [], sessions: [Session] = []) {
        self.id = id
        self.name = name
        self.isServer = isServer
        self.note = note
        self.state = state
        self.tone = tone
        self.monos = monos
        self.sessions = sessions
    }
}
