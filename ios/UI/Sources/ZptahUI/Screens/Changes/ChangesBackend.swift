import Foundation

/// What the Changes and Git tabs ask of the computer. It offers no merge and no discard to a remote device.
@MainActor public protocol ChangesBackend: Backend {
    /// The computer lets remote devices push ("Remote push in Git").
    var canPush: Bool { get }
    func projectChanges(_ ref: ProjectRef) async throws -> ProjectChanges
    func projectGit(_ ref: ProjectRef) async throws -> GitStatus
    func gitAction(_ ref: ProjectRef, _ action: GitAction) async throws -> GitReply
}

extension AppStore {
    public var changesBackend: (any ChangesBackend)? { backend as? any ChangesBackend }

    /// Staging and committing need Control.
    var canWriteGit: Bool { canAnswerNow && changesBackend != nil }
    var canPushGit: Bool { canWriteGit && changesBackend?.canPush == true }

    /// Reads the changes and the branch. What is on screen stays through a failed read.
    func loadChanges(_ ref: ProjectRef) async {
        guard let backend = changesBackend, computer.status == .online else {
            if project.changes.value == nil { project.changes = .failed(.offline) }
            if project.git.value == nil { project.git = .failed(.offline) }
            return
        }
        do {
            let changes = try await backend.projectChanges(ref)
            if project.ref == ref {
                project.changes = .value(changes)
                project.marks = changes.marks
            }
        } catch {
            if project.ref == ref, project.changes.value == nil { project.changes = .failed(error as? FileFailure ?? .unreadable) }
        }
        do {
            let git = try await backend.projectGit(ref)
            if project.ref == ref { project.git = .value(git) }
        } catch {
            if project.ref == ref, project.git.value == nil { project.git = .failed(error as? FileFailure ?? .unreadable) }
        }
    }

    /// Runs one Git action and reads the state again. One at a time.
    @discardableResult
    func runGit(_ ref: ProjectRef, _ action: GitAction) async -> GitReply? {
        guard canWriteGit, !project.working, let backend = changesBackend else { return nil }
        switch action {
        case .sync, .pullRequest, .commit(_, push: true):
            guard canPushGit else { project.problem = .pushOff; return nil }
        default: break
        }
        if case .commit(let message, _) = action, message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            project.problem = .emptyMessage
            return nil
        }
        project.working = true
        project.problem = nil
        var reply: GitReply?
        do {
            reply = try await backend.gitAction(ref, action)
        } catch {
            if project.ref == ref { project.problem = error as? GitFailure ?? .other("Git could not finish.") }
        }
        guard project.ref == ref else { return nil }
        project.working = false
        if reply?.pending == true { project.problem = .pending }
        await loadChanges(ref)
        return reply
    }

    /// What a confirmed push does.
    func push(_ ref: ProjectRef, _ step: PushStep) async {
        project.sheet = nil
        switch step {
        case .commitAndPush:
            if let reply = await runGit(ref, .commit(message: project.message, push: true)), !reply.pending {
                project.message = ""
                succeeded = "Committed and pushed"
                toast = succeeded
            }
        case .sync, .publish:
            if let reply = await runGit(ref, .sync), !reply.pending {
                succeeded = step == .sync ? "Synced" : "Branch published"
                toast = succeeded
            }
        case .pullRequest:
            if let reply = await runGit(ref, .pullRequest), !reply.pending {
                succeeded = "Pull request created"
                toast = succeeded
            }
        }
    }
}
