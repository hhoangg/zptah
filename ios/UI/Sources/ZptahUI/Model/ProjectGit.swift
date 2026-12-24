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
    /// Part of it is staged: that part goes into the next commit.
    public var isPartlyStaged: Bool { staged && unstaged }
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
    /// The files a commit takes something of, partly staged ones included.
    public var committed: [ChangedFile] { files.filter(\.staged) }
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
    /// No branch is checked out: `branch` is the commit. An older computer does not say.
    public var detached: Bool
    /// The commit it is on; an older computer does not say.
    public var head: String?
    /// What a confirm screen showing this sends with the action, so the computer refuses when it moved.
    public var expectation: GitExpectation? { head.map { GitExpectation(branch: branch, head: $0) } }
    public init(branch: String, changedFiles: Int = 0, remote: String = "origin", upstream: Bool = true, defaultBranch: String = "main", ahead: Int = 0, behind: Int = 0, aheadOfDefault: Int = 0, canGenerate: Bool = true, pullRequest: PullRequest? = nil, detached: Bool = false, head: String? = nil) {
        self.detached = detached
        self.head = head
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
        guard !remote.isEmpty, !detached else { return nil }
        if !upstream { return .publish }
        return ahead > 0 || behind > 0 ? .sync : nil
    }

    /// Whether a push asked about on `other` still sends the same: same branch, remote and commits.
    public func pushesTheSame(as other: GitStatus) -> Bool {
        branch == other.branch && head == other.head && detached == other.detached && remote == other.remote && upstream == other.upstream && defaultBranch == other.defaultBranch
            && ahead == other.ahead && behind == other.behind && aheadOfDefault == other.aheadOfDefault
    }

    public var canCreatePullRequest: Bool {
        !detached && !remote.isEmpty && pullRequest == nil && !defaultBranch.isEmpty && !onDefaultBranch && changedFiles == 0 && aheadOfDefault > 0 && behind == 0
    }
}

/// An action that leaves the computer, and so is asked about first.
public enum PushStep: String, Hashable, Sendable {
    case commitAndPush, sync, publish, pullRequest

    /// The same intent on the branch as it is now; `nil` when there is nothing of it left to do.
    public func on(_ git: GitStatus) -> PushStep? {
        switch self {
        case .commitAndPush: git.remote.isEmpty || git.detached ? nil : self
        case .sync, .publish: git.syncStep
        case .pullRequest: git.canCreatePullRequest ? self : nil
        }
    }
}

/// What the question before a push says.
public struct PushQuestion: Equatable, Sendable {
    public var title: String
    public var message: String
    public var button: String
    /// The red warning: the default branch, or a branch that may be it.
    public var toDefault: Bool
    /// "3 commits", where the sheet lists it.
    public var sends: String?

    public init(_ step: PushStep, _ git: GitStatus, computer: String) {
        let branch = HiddenText.name(git.branch), remote = HiddenText.name(git.remote)
        // Without knowing the default branch, this one may be it.
        let unknown = git.defaultBranch.isEmpty
        toDefault = step != .pullRequest && (git.onDefaultBranch || unknown)
        title = switch step {
        case .pullRequest: "Create a pull request?"
        case .publish: "Publish \(branch)?"
        case .commitAndPush, .sync: toDefault ? "Push to \(branch)?" : "Push \(branch)?"
        }
        button = step == .pullRequest ? "Create pull request" : toDefault ? (unknown ? "Push anyway" : "Push to default branch") : step == .publish ? "Publish" : "Push"
        sends = toDefault || step == .pullRequest ? nil : step == .publish ? "The branch" : Self.commits(git.ahead + (step == .commitAndPush ? 1 : 0))
        if step == .pullRequest {
            message = "Pushes \(branch) to \(remote) if needed, then asks to merge it into \(HiddenText.name(git.defaultBranch))."
            return
        }
        var lines: [String] = []
        if git.behind > 0, step == .sync {
            lines.append("First brings in \(Self.commits(git.behind)) from \(remote), with a merge if needed.")
        } else if git.behind > 0, step == .commitAndPush {
            // A commit is followed by a plain push, which git refuses when the branch is behind.
            lines.append("\(remote) has \(Self.commits(git.behind)) that \(branch) does not have, so the push will be rejected. Your commit stays on \(computer); use Sync after it.")
        }
        if git.onDefaultBranch {
            lines.append("\(branch) is the default branch. Your commits go to everyone who uses the repository.")
        } else if unknown {
            lines.append("\(computer) did not say which branch is the default, so this may be it.")
        } else {
            lines.append("This sends your work to \(remote).\nOther people can see it.")
        }
        message = lines.joined(separator: " ")
    }

    private static func commits(_ count: Int) -> String { count == 1 ? "1 commit" : "\(count) commits" }
}

/// The branch and commit the user confirmed an action against (`expectedBranch`, `expectedHead`).
public struct GitExpectation: Equatable, Sendable {
    public var branch: String
    public var head: String
    /// Files were staged when it was confirmed: a commit and push at another commit than its first try then has
    /// something new to commit, and is a new command.
    public var staged: Bool
    public init(branch: String, head: String, staged: Bool = false) {
        self.branch = branch
        self.head = head
        self.staged = staged
    }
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
    /// Another branch or commit than the one confirmed: nothing ran.
    case moved
    case offline
    /// What git said.
    case other(String)

    public static func from(code: String, message: String) -> GitFailure {
        let text = message.lowercased()
        if code == "forbidden" || code == "denied" { return .pushOff }
        // The wording is only read from a computer that sends no code.
        if code == "repository_changed" || code.isEmpty && text.hasPrefix("the repository changed") { return .moved }
        if text.contains("not a git repository") { return .notRepository }
        // Only a missing `gh`: a signed out one says how to sign in, and that is shown as it is.
        if text.contains("github cli (`gh`) is not installed") || text.contains("gh: command not found") { return .noGitHubCLI }
        if text.contains("no git remote") || text.contains("no configured push destination") { return .noRemote }
        return .other(message)
    }
}
