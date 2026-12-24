import Foundation
import Observation

/// A read of the computer: on its way, here, or refused.
public enum Loaded<Value> {
    case loading
    case value(Value)
    case failed(FileFailure)

    public var value: Value? { if case .value(let value) = self { value } else { nil } }
}

/// The sheets of the project pages.
public enum WorkSheet: Identifiable, Equatable, Sendable {
    case commit
    case confirm(PushStep)
    /// An address to open, shown first.
    case link(URL)
    public var id: String {
        switch self {
        case .commit: "commit"
        case .confirm(let step): step.rawValue
        case .link: "link"
        }
    }
}

/// What the project pages hold for the working copy that is open. Opening another one starts again.
@MainActor @Observable
public final class ProjectState {
    public private(set) var ref: ProjectRef?
    /// By path, "" for the root.
    public var folders: [String: Loaded<[ProjectEntry]>] = [:]
    public var expanded: Set<String> = []
    public var query = ""
    /// The samples draw the search with the keyboard up.
    public var focusesSearch = false
    /// `nil` while the computer is searched.
    public var matches: Loaded<[FileMatch]> = .loading
    /// The status letter of the changed files, by path.
    public var marks: [String: String] = [:]
    public var changes: Loaded<ProjectChanges> = .loading
    public var git: Loaded<GitStatus> = .loading
    /// What the commit sheet holds.
    public var message = ""
    /// The working copies with a Git action on its way. Opening another one and coming back does not forget it, so
    /// its buttons stay off.
    private var running: Set<ProjectRef> = []
    public var working: Bool { ref.map(running.contains) ?? false }
    /// What the question before a push was asked about.
    public var asked: GitStatus?
    /// The branch changed between the question and the tap, so it was asked again.
    public var askedAgain = false
    public var problem: GitFailure?
    public var sheet: WorkSheet? {
        didSet { if sheet == .commit, oldValue != .commit { commitSeen = git.value } }
    }
    /// The branch as it was when the commit sheet opened: what "Commit" confirms.
    public var commitSeen: GitStatus?

    public init() {}

    public func open(_ ref: ProjectRef) {
        guard ref != self.ref else { return }
        self.ref = ref
        folders = [:]
        expanded = []
        query = ""
        focusesSearch = false
        matches = .loading
        marks = [:]
        changes = .loading
        git = .loading
        message = ""
        asked = nil
        askedAgain = false
        commitSeen = nil
        problem = nil
        sheet = nil
    }

    public func setRunning(_ ref: ProjectRef, _ on: Bool) {
        if on { running.insert(ref) } else { running.remove(ref) }
    }

    /// The rows of the tree in the order they show, with their depth.
    public var rows: [TreeRow] {
        var rows: [TreeRow] = []
        func add(_ folder: String, depth: Int) {
            for entry in folders[folder]?.value ?? [] {
                let path = ProjectPath.join(folder, entry.name)
                let open = entry.isDirectory && expanded.contains(path)
                rows.append(TreeRow(path: path, entry: entry, depth: depth, open: open))
                if open { add(path, depth: depth + 1) }
            }
        }
        add("", depth: 0)
        return rows
    }
}

public struct TreeRow: Identifiable, Hashable, Sendable {
    public var path: String
    public var entry: ProjectEntry
    public var depth: Int
    public var open: Bool
    public var id: String { path }
}
