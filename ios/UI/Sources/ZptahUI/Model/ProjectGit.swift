import Foundation

public struct PatchLine: Hashable, Sendable {
    public enum Kind: String, Hashable, Sendable { case add, del, context, hunk }
    public var kind: Kind
    public var runs: [CodeRun]
    public var oldNumber: Int?
    public var newNumber: Int?
    public init(_ kind: Kind, _ text: String, old: Int? = nil, new: Int? = nil, runs: [CodeRun]? = nil) {
        self.kind = kind
        self.runs = runs ?? [CodeRun(text)]
        oldNumber = old
        newNumber = new
    }
    public var text: String { runs.map(\.text).joined() }
}

public struct ChangedFile: Identifiable, Hashable, Sendable {
    public var path: String
    /// "modified", "added", "deleted" or "untracked".
    public var status: String
    public var additions: Int
    public var deletions: Int
    public var staged: Bool
    public var unstaged: Bool
    public var lines: [PatchLine]
    /// A sensitive file: its changes stay on the computer.
    public var hidden: Bool
    public var id: String { path }
    public init(path: String, status: String = "modified", additions: Int = 0, deletions: Int = 0, staged: Bool = false, unstaged: Bool = true, lines: [PatchLine] = [], hidden: Bool = false) {
        self.path = path
        self.status = status
        self.additions = additions
        self.deletions = deletions
        self.staged = staged
        self.unstaged = unstaged
        self.lines = lines
        self.hidden = hidden
    }
    /// Wholly staged; a partly staged file stays with the others.
    public var isStaged: Bool { staged && !unstaged }
    /// "+12 −4".
    public var stat: String { ChangedFile.stat(additions, deletions) }
    public static func stat(_ additions: Int, _ deletions: Int) -> String {
        [additions > 0 ? "+\(additions)" : nil, deletions > 0 ? "−\(deletions)" : nil].compactMap { $0 }.joined(separator: " ")
    }
}

public struct ProjectChanges: Equatable, Sendable {
    public var branch: String
    public var files: [ChangedFile]
    public init(branch: String, files: [ChangedFile]) {
        self.branch = branch
        self.files = files
    }
    /// The status letter of each file, by path, as the tree shows it.
    public var marks: [String: String] {
        Dictionary(files.map { ($0.path, $0.status == "added" ? "A" : $0.status == "deleted" ? "D" : $0.status == "untracked" ? "U" : "M") }) { first, _ in first }
    }
    public var staged: [ChangedFile] { files.filter(\.isStaged) }
    public var unstaged: [ChangedFile] { files.filter { !$0.isStaged } }
    /// "3 files, +43 −4".
    public var summary: String {
        let count = files.count == 1 ? "1 file" : "\(files.count) files"
        let stat = ChangedFile.stat(files.map(\.additions).reduce(0, +), files.map(\.deletions).reduce(0, +))
        return stat.isEmpty ? count : "\(count), \(stat)"
    }
}

public struct GitStatus: Equatable, Sendable {
    public struct PullRequest: Equatable, Sendable {
        public var number: Int
        /// Only an https address is kept: the computer's reply is data, not a safe link by itself.
        public var url: URL?
        public init(number: Int, url: String) {
            self.number = number
            self.url = GitStatus.webAddress(url)
        }
    }

    public var branch: String
    public var changedFiles: Int
    /// The name of the remote, empty without one.
    public var remote: String
    public var upstream: Bool
    public var defaultBranch: String
    public var ahead: Int
    public var behind: Int
    public var aheadOfDefault: Int
    public var canGenerate: Bool
    public var pullRequest: PullRequest?
    public init(branch: String, changedFiles: Int = 0, remote: String = "origin", upstream: Bool = true, defaultBranch: String = "main", ahead: Int = 0, behind: Int = 0, aheadOfDefault: Int = 0, canGenerate: Bool = true, pullRequest: PullRequest? = nil) {
        self.branch = branch
        self.changedFiles = changedFiles
        self.remote = remote
        self.upstream = upstream
        self.defaultBranch = defaultBranch
        self.ahead = ahead
        self.behind = behind
        self.aheadOfDefault = aheadOfDefault
        self.canGenerate = canGenerate
        self.pullRequest = pullRequest
    }

    public var onDefaultBranch: Bool { !defaultBranch.isEmpty && branch == defaultBranch }

    public static func webAddress(_ text: String) -> URL? {
        guard text.allSatisfy({ $0.isASCII && !$0.isWhitespace }), let parts = URLComponents(string: text),
              parts.scheme == "https", parts.user == nil, parts.password == nil, parts.host?.isEmpty == false else { return nil }
        return parts.url
    }

    /// What can be sent from here: publishing, syncing or opening a pull request.
    public var syncStep: PushStep? {
        guard !remote.isEmpty else { return nil }
        return upstream ? .sync : .publish
    }

    public var canCreatePullRequest: Bool {
        !remote.isEmpty && pullRequest == nil && !defaultBranch.isEmpty && !onDefaultBranch && changedFiles == 0 && aheadOfDefault > 0 && behind == 0
    }
}

/// An action that leaves the computer, and so is asked about first.
public enum PushStep: String, Hashable, Sendable {
    case commitAndPush, sync, publish, pullRequest
}

public enum GitAction: Equatable, Sendable {
    case stage([String]), unstage([String]), stageAll, unstageAll, generate
    case commit(message: String, push: Bool)
    case sync, pullRequest
}

public struct GitReply: Equatable, Sendable {
    /// The computer is still at it.
    public var pending: Bool
    public var message: String?
    public var url: URL?
    public init(pending: Bool = false, message: String? = nil, url: URL? = nil) {
        self.pending = pending
        self.message = message
        self.url = url
    }
}

/// Why a Git action did not happen.
public enum GitFailure: Error, Equatable, Sendable {
    case pending
    case emptyMessage
    case noRemote
    case noGitHubCLI
    case pushOff
    case notRepository
    case offline
    /// What git said.
    case other(String)

    public static func from(code: String, message: String) -> GitFailure {
        let text = message.lowercased()
        if code == "forbidden" || code == "denied" { return .pushOff }
        if text.contains("not a git repository") { return .notRepository }
        // Only a missing `gh`: a signed out one says how to sign in, and that is shown as it is.
        if text.contains("github cli (`gh`) is not installed") || text.contains("gh: command not found") { return .noGitHubCLI }
        if text.contains("no git remote") || text.contains("no configured push destination") { return .noRemote }
        return .other(message)
    }
}
