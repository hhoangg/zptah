import Foundation

/// A working copy on the computer: a project, or one of its worktrees. What files, changes, git and the terminal open.
public struct ProjectRef: Hashable, Sendable {
    public var projectId: String
    /// `nil` for the project's own folder.
    public var worktreePath: String?
    public var name: String
    public var branch: String
    /// A cloud session keeps its files in the cloud: they cannot be read from the computer.
    public var cloud: Bool
    public init(projectId: String, worktreePath: String? = nil, name: String, branch: String = "", cloud: Bool = false) {
        self.projectId = projectId
        self.worktreePath = worktreePath
        self.name = name
        self.branch = branch
        self.cloud = cloud
    }
}

/// The tabs of a project's page.
public enum ProjectTab: Hashable, Sendable, CaseIterable { case files, changes, git }
