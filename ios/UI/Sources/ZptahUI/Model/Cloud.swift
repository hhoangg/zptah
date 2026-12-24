import Foundation
import Observation

/// The state of a cloud instance, in the computer's words. Anything else reads as "Not connected".
public enum CloudState: String, Sendable {
    case available, starting, stopping, stopped, unavailable, unknown
}

public struct CloudInstance: Identifiable, Hashable, Sendable {
    public struct Session: Identifiable, Hashable, Sendable {
        public var id: String
        public var title: String
        public var busy: Bool

        public init(id: String, title: String, busy: Bool = false) {
            self.id = id
            self.title = title
            self.busy = busy
        }
    }

    /// "sandbox" or "codespace".
    public var kind: String
    public var instance: String
    public var name: String
    public var state: CloudState
    public var lastUsedAt: Date?
    public var sessions: [Session]
    /// Only what the computer sends, and only ever shown as an estimate.
    public var pricePerHour: Double?
    /// A stop was asked and has not happened yet.
    public var stopRequested: Bool

    public var id: String { "\(kind)/\(instance)" }

    public init(kind: String, instance: String, name: String, state: CloudState, lastUsedAt: Date? = nil, sessions: [Session] = [],
                pricePerHour: Double? = nil, stopRequested: Bool = false) {
        self.kind = kind
        self.instance = instance
        self.name = name
        self.state = state
        self.lastUsedAt = lastUsedAt
        self.sessions = sessions
        self.pricePerHour = pricePerHour
        self.stopRequested = stopRequested
    }

    public var price: String? { pricePerHour.map { String(format: "About $%.2f/hour", $0) } }

    /// The session a resume names: the computer wakes the instance that session runs on.
    public var resumeSession: Session? { sessions.first { !$0.busy } ?? sessions.first }
}

public struct CloudList: Equatable, Sendable {
    public var instances: [CloudInstance]
    /// Running instances this phone is not shown.
    public var others: Int
    /// The computer is still reading some of them.
    public var loading: Bool

    public init(instances: [CloudInstance], others: Int = 0, loading: Bool = false) {
        self.instances = instances
        self.others = others
        self.loading = loading
    }
}

/// One step of a start, a move to the cloud or a move back.
public struct CloudStep: Identifiable, Hashable, Sendable {
    public enum Status: Hashable, Sendable { case waiting, running, done, failed, attention }

    public var id: String
    public var title: String
    public var note: String?
    public var status: Status
    /// "1m 05s", or a time of day.
    public var time: String?

    public init(_ id: String, _ title: String, _ status: Status, note: String? = nil, time: String? = nil) {
        self.id = id
        self.title = title
        self.status = status
        self.note = note
        self.time = time
    }
}

/// What a chat knows about the instance it runs on.
public struct SessionCloud: Equatable, Sendable {
    public var kind: String
    public var instance: String
    public var state: CloudState
    /// While it starts, or after a start that failed.
    public var startup: [CloudStep]
    public var startupError: String?
    /// "About 2 min left", when the computer says.
    public var eta: String?
    /// A failed start left an instance that bills.
    public var kept: Bool
    public var stopsAt: Date?
    /// While it moves to the cloud.
    public var move: [CloudStep]

    public init(kind: String, instance: String = "", state: CloudState, startup: [CloudStep] = [], startupError: String? = nil, eta: String? = nil,
                kept: Bool = false, stopsAt: Date? = nil, move: [CloudStep] = []) {
        self.kind = kind
        self.instance = instance
        self.state = state
        self.startup = startup
        self.startupError = startupError
        self.eta = eta
        self.kept = kept
        self.stopsAt = stopsAt
        self.move = move
    }

    public var starting: Bool { !startup.isEmpty && startupError == nil && state != .available }
    public var startFailed: Bool { startupError != nil }
    public var moving: Bool { !move.isEmpty }
    public var moveFailed: Bool { move.contains { $0.status == .failed } }
    public var moveStep: Int { (move.firstIndex { $0.status == .running || $0.status == .failed } ?? move.count - 1) + 1 }

    public static let startupSteps = [
        ("create", "Create the instance"), ("provision", "Provision resources"), ("buildContainer", "Build the container"),
        ("blockingCommands", "Run setup commands"), ("configureCodespace", "Configure the codespace"), ("connect", "Connect to the instance"),
        ("openProject", "Open the project"), ("claudeSetup", "Set up Claude"), ("lifecycleCommands", "Run lifecycle commands"),
    ]
    public static let moveSteps = [
        ("snapshot", "Snapshot the workspace"), ("push", "Push the code"), ("workspace", "Prepare the workspace"), ("upload", "Upload the session"),
        ("restoreCode", "Restore the code"), ("restoreConversation", "Restore the conversation"), ("flip", "Switch the session over"),
    ]
}

/// A session coming back from the cloud to the computer.
public struct MoveBack: Equatable, Sendable {
    public enum Phase: Equatable, Sendable { case waiting, moving, done, failed }

    public var phase: Phase
    public var steps: [CloudStep]
    /// Where the code went, and what changed there.
    public var branch: String?
    public var changes: String?
    public var instanceDeleted: Bool

    public init(phase: Phase, steps: [CloudStep] = [], branch: String? = nil, changes: String? = nil, instanceDeleted: Bool = false) {
        self.phase = phase
        self.steps = steps
        self.branch = branch
        self.changes = changes
        self.instanceDeleted = instanceDeleted
    }
}

/// S182: why a session cannot come back now.
public enum MoveRefusal: Hashable, CaseIterable, Sendable {
    case turnRunning, otherMove, busy, off

    public static func of(_ code: String) -> MoveRefusal? {
        switch code {
        case "session_busy", "busy": .turnRunning
        case "move_in_progress", "conflict": .otherMove
        case "instance_busy", "auto_stopping": .busy
        case "disabled", "forbidden", "denied": .off
        default: nil
        }
    }
}

public struct CloudSettingsInfo: Equatable, Sendable {
    public struct Account: Identifiable, Hashable, Sendable {
        public var id: String
        public var name: String
        public var note: String
        public var works: Bool

        public init(id: String, name: String, note: String, works: Bool = true) {
            self.id = id
            self.name = name
            self.note = note
            self.works = works
        }
    }

    public struct Project: Identifiable, Hashable, Sendable {
        public var id: String
        public var name: String
        /// "codespace" or "sandbox".
        public var backend: String
        public var machine: String
        public var idleMinutes: Int
        public var branch: String
        public var devcontainer: String
        public var account: String?

        public init(id: String, name: String, backend: String, machine: String = "", idleMinutes: Int = 30, branch: String = "",
                    devcontainer: String = "", account: String? = nil) {
            self.id = id
            self.name = name
            self.backend = backend
            self.machine = machine
            self.idleMinutes = idleMinutes
            self.branch = branch
            self.devcontainer = devcontainer
            self.account = account
        }
    }

    /// Who GitHub is signed in as on the computer; `nil` when nobody.
    public var github: String?
    public var copySetup: Bool
    public var copyInstructions: Bool
    /// The computer's words on what copying sends; shown before it is turned on the first time.
    public var notice: String
    public var noticeAccepted: Bool
    public var accounts: [Account]
    public var projects: [Project]
    public var idleRange: ClosedRange<Int>
    /// This phone is limited to some projects: the copy and the Docker accounts are the computer's alone.
    public var scoped: Bool

    public init(github: String?, copySetup: Bool, copyInstructions: Bool, notice: String = "", noticeAccepted: Bool = true,
                accounts: [Account] = [], projects: [Project] = [], idleRange: ClosedRange<Int> = 5...240, scoped: Bool = false) {
        self.github = github
        self.copySetup = copySetup
        self.copyInstructions = copyInstructions
        self.notice = notice
        self.noticeAccepted = noticeAccepted
        self.accounts = accounts
        self.projects = projects
        self.idleRange = idleRange
        self.scoped = scoped
    }
}

public enum CloudSettingsChange: Equatable, Sendable {
    /// `acknowledge` goes only after the user saw the notice.
    case copySetup(Bool, acknowledge: Bool)
    case copyInstructions(Bool)
    case project(CloudSettingsInfo.Project)
}

/// What removing a Docker account would touch.
public struct RemovalPlan: Equatable, Hashable, Sendable {
    public var id: String
    public var accountId: String
    public var name: String
    public var projects: [String]
    /// Sandboxes of the account that still exist, and bill.
    public var live: [String]
    /// What the computer could not check.
    public var warning: String?

    public init(id: String, accountId: String, name: String, projects: [String], live: [String] = [], warning: String? = nil) {
        self.id = id
        self.accountId = accountId
        self.name = name
        self.projects = projects
        self.live = live
        self.warning = warning
    }
}

public enum CloudSheet: Identifiable, Hashable, Sendable {
    case stop(CloudInstance)
    /// Stopping the instance of one chat.
    case stopSession(String)
    case resume(CloudInstance)
    case move(session: String, project: String, title: String)
    case moveBack(session: String)
    case cancelMove(session: String)
    case remove(RemovalPlan)
    case notice(String)

    public var id: String {
        switch self {
        case .stop(let instance): "stop \(instance.id)"
        case .stopSession(let session): "stop session \(session)"
        case .resume(let instance): "resume \(instance.id)"
        case .move(let session, _, _): "move \(session)"
        case .moveBack(let session): "back \(session)"
        case .cancelMove(let session): "cancel \(session)"
        case .remove(let plan): "remove \(plan.id)"
        case .notice: "notice"
        }
    }
}

/// What the cloud pages and sheets share. Nothing billable starts from here without a tap.
@MainActor @Observable public final class CloudPageState {
    public var sheet: CloudSheet?
    public var busy = false
    /// Goes up after a change, so the page under a sheet reads again.
    public var revision = 0
    public var problem: String?

    public init() {}

    public func wipe() {
        sheet = nil
        busy = false
        problem = nil
    }
}
