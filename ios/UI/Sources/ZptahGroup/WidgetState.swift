import Foundation

// What the app keeps in the app group for the widgets: the last thing each computer listed, with when it was read.
// Titles, projects and Mono names only. No message text, nothing an approval or a question says, no vault data.

public struct WidgetSession: Codable, Equatable, Identifiable, Sendable {
    public enum Status: String, Codable, Sendable { case needsYou, working, done, failed, idle }

    public var id: String
    public var title: String
    public var project: String
    public var status: Status
    public var at: Date

    public init(id: String, title: String, project: String, status: Status, at: Date) {
        self.id = id
        self.title = title
        self.project = project
        self.status = status
        self.at = at
    }
}

/// Something waiting for an answer. `title` is the name of the chat it waits in.
public struct WidgetNeed: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var mono: Bool
    public var title: String
    public var detail: String
    public var question: Bool
    public var at: Date?

    public init(id: String, mono: Bool, title: String, detail: String, question: Bool, at: Date?) {
        self.id = id
        self.mono = mono
        self.title = title
        self.detail = detail
        self.question = question
        self.at = at
    }
}

public struct WidgetMono: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var name: String
    public var mascot: String
    /// 0xRRGGBB
    public var color: UInt32

    public init(id: String, name: String, mascot: String, color: UInt32) {
        self.id = id
        self.name = name
        self.mascot = mascot
        self.color = color
    }
}

public struct WidgetComputer: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var name: String
    public var online: Bool
    /// When this was last read from the computer.
    public var savedAt: Date
    public var needs: [WidgetNeed]
    public var sessions: [WidgetSession]
    public var monos: [WidgetMono]
    /// Kept apart from the lists, which are empty while names are off.
    public var running: Int
    public var waiting: Int
    public var questions: Int

    public init(id: String, name: String, online: Bool, savedAt: Date, needs: [WidgetNeed], sessions: [WidgetSession], monos: [WidgetMono]) {
        self.id = id
        self.name = name
        self.online = online
        self.savedAt = savedAt
        self.needs = needs
        self.sessions = sessions
        self.monos = monos
        running = sessions.filter { $0.status == .working }.count
        waiting = needs.count
        questions = needs.filter(\.question).count
    }

    /// Counts only.
    public var withoutNames: WidgetComputer {
        var copy = self
        copy.needs = []
        copy.sessions = []
        copy.monos = []
        return copy
    }
}

public struct WidgetState: Codable, Equatable, Sendable {
    /// Computers this phone is paired with, shown or not.
    public var paired: [WidgetPaired]
    /// What was read, for the computers that are shown.
    public var computers: [WidgetComputer]

    public init(paired: [WidgetPaired] = [], computers: [WidgetComputer] = []) {
        self.paired = paired
        self.computers = computers
    }
}

public struct WidgetPaired: Codable, Equatable, Identifiable, Sendable {
    public var id: String
    public var name: String
    public var server: Bool

    public init(id: String, name: String, server: Bool = false) {
        self.id = id
        self.name = name
        self.server = server
    }
}

/// What the person chose on this phone (S288).
public struct WidgetOptions: Codable, Equatable, Sendable {
    public var namesAndText: Bool
    /// Lock screen widgets show counts only.
    public var hideWhileLocked: Bool
    public var hiddenComputers: [String]
    /// The Monos for quick messages; empty means the first ones.
    public var monos: [String]

    public init(namesAndText: Bool = true, hideWhileLocked: Bool = true, hiddenComputers: [String] = [], monos: [String] = []) {
        self.namesAndText = namesAndText
        self.hideWhileLocked = hideWhileLocked
        self.hiddenComputers = hiddenComputers
        self.monos = monos
    }
}

/// The two files of the widgets. Both go when the account is cleared, with the folder.
public struct WidgetStore {
    public static let stateFile = "widgets.json"
    public static let optionsFile = "widget-options.json"

    public let folder: SharedFolder

    /// Where the privacy switches are kept: the folder goes with every sign-out, they do not.
    let shared: SharedState

    public init(folder: SharedFolder, shared: SharedState = SharedState()) {
        self.folder = folder
        self.shared = shared
    }

    /// `nil` when nobody is signed in.
    public func state() -> WidgetState? { folder.read(WidgetState.self, from: Self.stateFile) }
    public func options() -> WidgetOptions {
        var options = folder.read(WidgetOptions.self, from: Self.optionsFile) ?? WidgetOptions()
        options.namesAndText = shared.namesAndText
        options.hiddenComputers = shared.hiddenComputers
        return options
    }
    public func save(_ state: WidgetState) throws { try folder.write(state, to: Self.stateFile) }
    public func save(_ options: WidgetOptions) throws {
        shared.namesAndText = options.namesAndText
        shared.hiddenComputers = options.hiddenComputers
        try folder.write(options, to: Self.optionsFile)
    }

    /// The state with one computer's latest reading, or with it marked offline when there is none. What the person
    /// turned off is not written at all.
    public static func merged(_ old: WidgetState?, paired: [WidgetPaired], reading: WidgetComputer?, offline: String?, options: WidgetOptions) -> WidgetState {
        let ids = Set(paired.map(\.id))
        var computers = old?.computers ?? []
        if let reading {
            computers.removeAll { $0.id == reading.id }
            computers.append(reading)
        }
        if let offline, let at = computers.firstIndex(where: { $0.id == offline }) { computers[at].online = false }
        computers.removeAll { !ids.contains($0.id) || options.hiddenComputers.contains($0.id) }
        var paired = paired
        if !options.namesAndText {
            // A computer's name is a name too.
            let placeholder = Dictionary(paired.enumerated().map { ($1.id, "Computer \($0 + 1)") }, uniquingKeysWith: { first, _ in first })
            paired = paired.map { WidgetPaired(id: $0.id, name: placeholder[$0.id] ?? "Computer", server: $0.server) }
            computers = computers.map { computer in
                var copy = computer.withoutNames
                copy.name = placeholder[computer.id] ?? "Computer"
                return copy
            }
        }
        return WidgetState(paired: paired, computers: computers)
    }
}
