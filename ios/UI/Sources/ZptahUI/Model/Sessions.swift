import Foundation

/// A project of the computer, as the workspace lists it.
public struct ProjectSummary: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var branch: String?

    public init(id: String, name: String, branch: String? = nil) {
        self.id = id
        self.name = name
        self.branch = branch
    }
}

/// The agents a session can run on, by the computer's ids. The filter leaves the chosen ones out.
public enum Agents {
    public static let all: [(id: String, name: String)] = [
        ("claude", "Claude"), ("codex", "Codex"), ("cursor", "Cursor"), ("opencode", "OpenCode"), ("grok", "Grok"), ("pi", "Pi"),
        ("omp", "OMP"), ("fx", "FX"), ("hermes", "Hermes"), ("antigravity", "Antigravity"), ("devin", "Devin"),
    ]
    /// The ones listed before "More agents".
    static let first = 4
}

/// What a session can be started with. What the computer did not send is left out, never invented.
public struct NewSessionOptions: Hashable, Sendable {
    public struct Worktree: Hashable, Sendable {
        public var path: String
        public var name: String
        public init(path: String, name: String) {
            self.path = path
            self.name = name
        }
    }

    public struct Cloud: Hashable, Sendable {
        public struct Kind: Hashable, Sendable {
            /// "sandbox" or "codespace".
            public var id: String
            public var ready: Bool
            /// "About $0.36 per hour". No computer sends a price yet.
            public var price: String?
            public init(_ id: String, ready: Bool, price: String? = nil) {
                self.id = id
                self.ready = ready
                self.price = price
            }
        }

        public var kinds: [Kind]
        public var branches: [String]
        public var machines: [ModelCatalog.Choice]
        public var sizes: [ModelCatalog.Choice]

        public init(kinds: [Kind], branches: [String] = [], machines: [ModelCatalog.Choice] = [], sizes: [ModelCatalog.Choice] = []) {
            self.kinds = kinds
            self.branches = branches
            self.machines = machines
            self.sizes = sizes
        }
    }

    public var worktrees: [Worktree]
    public var catalog: ModelCatalog?
    public var cloud: Cloud?
    /// Why the computer offers no cloud: its "Remote cloud start" setting is off.
    public var cloudOff: Bool
    /// The samples draw some choices already made (S60, S61).
    public var presetCloud: CloudTarget?
    public var presetNewWorktree = false
    public var presetPlaceSheet = false

    public init(worktrees: [Worktree] = [], catalog: ModelCatalog? = nil, cloud: Cloud? = nil, cloudOff: Bool = false) {
        self.worktrees = worktrees
        self.catalog = catalog
        self.cloud = cloud
        self.cloudOff = cloudOff
    }
}

/// Where a new session runs in the cloud. `nil` fields take the computer's default.
public struct CloudTarget: Hashable, Sendable {
    public var kind: String
    public var instance: String?
    public var branch: String?
    public var machine: String?
    public var size: String?

    public init(kind: String, instance: String? = nil, branch: String? = nil, machine: String? = nil, size: String? = nil) {
        self.kind = kind
        self.instance = instance
        self.branch = branch
        self.machine = machine
        self.size = size
    }

    public static func name(_ kind: String) -> String { kind == "codespace" ? "GitHub codespace" : "Docker sandbox" }
}

public struct NewSessionDraft: Hashable, Sendable {
    public enum Workspace: Hashable, Sendable { case folder, newWorktree, worktree(String) }

    public var projectId: String
    public var text = ""
    /// `nil` runs on the computer.
    public var cloud: CloudTarget?
    public var workspace = Workspace.folder
    public var harness: String?
    public var model: String?
    public var settings: [String: String] = [:]
    public var access: String?
    public var account: String?
    public var attachments: [ComposerAttachment] = []

    public init(projectId: String) { self.projectId = projectId }
}

/// The sheets of the session list and of a session's menu. Presented over the whole app, so the list and a chat share them.
public enum SessionSheet: Identifiable, Hashable, Sendable {
    case filter, project
    // The sheets of the computers live here too: the app presents one sheet at a time.
    case switchComputer
    case revokeLink(LinkedPeer)
    case linkComputer
    case actions(SessionSummary)
    case edit(SessionSummary)
    case archive(SessionSummary)
    case delete(SessionSummary)
    case folder(SessionFolder)
    case renameFolder(SessionFolder)

    public var id: String {
        switch self {
        case .filter: "filter"
        case .project: "project"
        case .switchComputer: "switch"
        case .revokeLink(let p): "revoke/\(p.id)"
        case .linkComputer: "link"
        case .actions(let s): "actions/\(s.id)"
        case .edit(let s): "edit/\(s.id)"
        case .archive(let s): "archive/\(s.id)"
        case .delete(let s): "delete/\(s.id)"
        case .folder(let f): "folder/\(f.id)"
        case .renameFolder(let f): "rename/\(f.id)"
        }
    }

    /// The design's height of the sheet, counted from the screen edge.
    var height: CGFloat {
        switch self {
        case .filter: 690
        case .project: 420
        case .switchComputer, .linkComputer: 600
        case .revokeLink: 450
        case .actions: 724
        case .edit: 672
        case .archive(let session): session.isCloud ? 560 : 450
        case .delete: 430
        case .folder: 560
        case .renameFolder: 672
        }
    }
}

/// The sessions of a project past the recent ones the workspace carries.
public struct OlderSessions: Hashable, Sendable {
    public var sessions: [SessionSummary] = []
    /// `nil` until the first page was asked for.
    public var hasMore: Bool?
    public var loading = false
    public var failed = false
    /// How many the computer has counted past; the next page starts here.
    public var offset = 0

    public init(sessions: [SessionSummary] = [], hasMore: Bool? = nil, loading: Bool = false, failed: Bool = false, offset: Int = 0) {
        self.sessions = sessions
        self.hasMore = hasMore
        self.loading = loading
        self.failed = failed
        self.offset = offset
    }
}

/// The session list's part of the backend: parts 3.9.
@MainActor
public protocol SessionsBackend: AnyObject {
    /// Files, changes and git have pages.
    var offersProjectPages: Bool { get }
    /// Moving to the cloud has a page only in the samples so far.
    var offersCloudMove: Bool { get }
    /// "+43 −4" beside Changes; `nil` when not known.
    func changes(of session: SessionSummary) -> String?
    /// How many actions are allowed in it; `nil` hides the row, when that list is not there.
    func allowedActionCount(of session: SessionSummary) -> Int?
    /// "about $0.36/hour" for a cloud session; `nil` when the computer sends no price.
    func hourlyPrice(of session: SessionSummary) -> String?

    func newSessionOptions(projectId: String) async throws -> NewSessionOptions
    /// The session that started, when the computer says which.
    func start(_ draft: NewSessionDraft) async throws -> ChatRef?

    func rename(_ session: SessionSummary, to title: String) async throws
    /// `nil` takes it out of its folder.
    func move(_ session: SessionSummary, to folder: SessionFolder?) async throws
    func createFolder(_ name: String, with session: SessionSummary) async throws
    func rename(_ folder: SessionFolder, to name: String) async throws
    func ungroup(_ folder: SessionFolder) async throws
    /// `stopInstance` is asked for a cloud session only.
    func archive(_ session: SessionSummary, stopInstance: Bool?) async throws
    func delete(_ session: SessionSummary) async throws
    /// Whether the computer still lists the session; `nil` when that could not be told.
    func isListed(_ session: SessionSummary) async throws -> Bool?

    func loadOlder(_ project: ProjectSummary) async
}
