import Foundation
import Observation

/// What the Computer settings page says next to each row. A value the computer did not send is left out.
public struct ComputerSummary: Equatable, Sendable {
    /// The computer's id in the account, for the pages that edit it.
    public var computerId: String?
    public var os: String?
    public var fingerprint: String?
    public var healthNote: String?
    public var updateVersion: String?
    public var projectsShared: String?
    public var devicesToConfirm: Int?
    public var allowedActions: Int?
    public var linkedComputers: Int?

    public init(computerId: String? = nil, os: String? = nil, fingerprint: String? = nil, healthNote: String? = nil, updateVersion: String? = nil,
                projectsShared: String? = nil, devicesToConfirm: Int? = nil, allowedActions: Int? = nil, linkedComputers: Int? = nil) {
        self.computerId = computerId
        self.os = os
        self.fingerprint = fingerprint
        self.healthNote = healthNote
        self.updateVersion = updateVersion
        self.projectsShared = projectsShared
        self.devicesToConfirm = devicesToConfirm
        self.allowedActions = allowedActions
        self.linkedComputers = linkedComputers
    }
}

/// A phone or browser and what the computer lets it do.
public struct DeviceAccess: Identifiable, Hashable, Sendable {
    public enum Access: Hashable, Sendable { case waiting, read, control }
    public enum Form: Hashable, Sendable { case phone, laptop, other }

    public var id: String
    public var name: String
    public var fingerprint: String
    public var access: Access
    public var form: Form
    public var current: Bool
    public var lastUsed: Date?
    /// Read only was asked for and the computer has not applied it: it still has Control.
    public var requestedRead: Bool

    public init(id: String, name: String, fingerprint: String, access: Access, form: Form = .other, current: Bool = false, lastUsed: Date? = nil, requestedRead: Bool = false) {
        self.id = id
        self.name = name
        self.fingerprint = fingerprint
        self.access = access
        self.form = form
        self.current = current
        self.lastUsed = lastUsed
        self.requestedRead = requestedRead
    }
}

public struct DeviceList: Equatable, Sendable {
    public var devices: [DeviceAccess]
    /// Whether this phone may open a terminal; `nil` when the computer does not say.
    public var webTerminal: Bool?

    public init(devices: [DeviceAccess], webTerminal: Bool? = nil) {
        self.devices = devices
        self.webTerminal = webTerminal
    }
}

/// One account of a model provider on the computer, with how much of its limits is used.
public struct UsageAccount: Identifiable, Hashable, Sendable {
    public struct Meter: Hashable, Sendable {
        public var title: String
        public var percent: Int
        public var reset: String

        public init(title: String, percent: Int, reset: String) {
            self.title = title
            self.percent = min(100, max(0, percent))
            self.reset = reset
        }
    }

    public var id: String
    public var provider: String
    public var name: String
    public var isDefault: Bool
    public var inUse: Bool
    public var updatedAt: Date?
    /// The last reading is old: the computer could not ask again.
    public var stale: Bool
    /// What the computer says when it has no reading.
    public var problem: String?
    public var meters: [Meter]

    public init(id: String, provider: String, name: String, isDefault: Bool = false, inUse: Bool = false, updatedAt: Date? = nil,
                stale: Bool = false, problem: String? = nil, meters: [Meter]) {
        self.id = id
        self.provider = provider
        self.name = name
        self.isDefault = isDefault
        self.inUse = inUse
        self.updatedAt = updatedAt
        self.stale = stale
        self.problem = problem
        self.meters = meters
    }

    public var almostFull: Bool { meters.contains { $0.percent >= 90 } }
}

public struct RunningSession: Identifiable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var note: String
    public var age: String

    public init(id: String, title: String, note: String = "", age: String = "") {
        self.id = id
        self.title = title
        self.note = note
        self.age = age
    }
}

public struct UpdateStatus: Equatable, Sendable {
    public var current: String
    public var latest: String
    public var available: Bool
    public var running: [RunningSession]
    /// Why the last install failed.
    public var lastFailure: String?
    /// The update feed could not be read, so `latest` says nothing.
    public var checkError: String?
    public var problem: String? { lastFailure ?? checkError }

    public init(current: String, latest: String, available: Bool, running: [RunningSession] = [], lastFailure: String? = nil, checkError: String? = nil) {
        self.current = current
        self.latest = latest
        self.available = available
        self.running = running
        self.lastFailure = lastFailure
        self.checkError = checkError
    }

    /// Whether an install that started on version `from` is over: it failed, or the computer runs another one. A
    /// check that failed says neither.
    public func ends(updateFrom from: String?) -> Bool {
        lastFailure != nil || (from.map { current != $0 } ?? false) || (checkError == nil && !available)
    }
}

public enum UpdateAnswer: Equatable, Sendable {
    case updating
    /// Nothing happened: these sessions would be interrupted and the user has not seen them.
    case needsConfirmation([RunningSession])
    case upToDate
}

/// Slack, Dot and trusted sites of the computer, to look at.
public struct Integrations: Equatable, Sendable {
    public struct Row: Identifiable, Hashable, Sendable {
        public var id: String
        public var title: String
        public var note: String
        public var value: String
        public var waiting: Bool

        public init(_ title: String, note: String, value: String, waiting: Bool = false) {
            id = title
            self.title = title
            self.note = note
            self.value = value
            self.waiting = waiting
        }
    }

    public var slack: [Row]
    public var threads: [Row]
    public var sites: [Row]

    public init(slack: [Row], threads: [Row], sites: [Row]) {
        self.slack = slack
        self.threads = threads
        self.sites = sites
    }
}

/// What a new chat starts with on one computer, kept on this phone. An empty value follows the computer.
public struct SessionDefault: Codable, Equatable, Sendable {
    public var model: String?
    public var modelName: String?
    public var harness: String?
    public var effort: String?
    public var access: String?

    public init(model: String? = nil, modelName: String? = nil, harness: String? = nil, effort: String? = nil, access: String? = nil) {
        self.model = model
        self.modelName = modelName
        self.harness = harness
        self.effort = effort
        self.access = access
    }

    private static let key = "zptah.sessionDefaults"
    private static var all: [String: SessionDefault] {
        UserDefaults.standard.data(forKey: key).flatMap { try? JSONDecoder().decode([String: SessionDefault].self, from: $0) } ?? [:]
    }

    public static func read(_ computer: String) -> SessionDefault { all[computer] ?? SessionDefault() }

    public static func write(_ value: SessionDefault, for computer: String) {
        var values = all
        values[computer] = value == SessionDefault() ? nil : value
        if let data = try? JSONEncoder().encode(values) { UserDefaults.standard.set(data, forKey: key) }
    }

    public static func clear() { UserDefaults.standard.removeObject(forKey: key) }

    /// Changes only what the computer still offers; full access is never preset from a phone.
    public func apply(to draft: inout NewSessionDraft, catalog: ModelCatalog) {
        if let access, access != "full-access", catalog.accessModes.contains(where: { $0.id == access }) { draft.access = access }
        guard let model, let found = catalog.models.first(where: { $0.id == model && $0.harness == harness }) else { return }
        // The account belongs to a provider: another provider's model takes its own default.
        if found.harness != draft.harness { draft.account = nil; draft.settings = [:] }
        draft.model = found.id
        draft.harness = found.harness
        if let key = found.effortKey, let effort, found.efforts.contains(where: { $0.id == effort }) { draft.settings[key] = effort }
    }
}

public enum ComputerSheet: Identifiable, Hashable, Sendable {
    case update([RunningSession])
    case revoke(DeviceAccess)
    case confirm(DeviceAccess)
    case lower
    case forget

    public var id: String {
        switch self {
        case .update: "update"
        case .revoke(let device): "revoke \(device.id)"
        case .confirm(let device): "confirm \(device.id)"
        case .lower: "lower"
        case .forget: "forget"
        }
    }
}

/// What the computer settings pages share. What a page reads stays with the page.
@MainActor @Observable public final class ComputerSettingsState {
    public var sheet: ComputerSheet?
    public var busy = false
    public var updating = false
    /// The version the computer had when the install started.
    public var updatingFrom: String?
    /// Goes up after a change, so the page under a sheet reads again.
    public var revision = 0
    public var bugText = ""
    public var bugIncludesErrors = true
    /// `nil` is GitHub; else the Mono that gets the draft.
    public var bugMono: String?

    public init() {}

    public func wipe() {
        sheet = nil
        busy = false
        updating = false
        updatingFrom = nil
        bugText = ""
        bugIncludesErrors = true
        bugMono = nil
    }
}
