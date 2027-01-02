import Foundation

/// What the Changes and Git tabs ask of the computer. It offers no merge and no discard to a remote device.
@MainActor public protocol ChangesBackend: Backend {
    /// The computer lets remote devices push ("Remote push in Git").
    var canPush: Bool { get }
    func projectChanges(_ ref: ProjectRef) async throws -> ProjectChanges
    func projectGit(_ ref: ProjectRef) async throws -> GitStatus
    func gitAction(_ ref: ProjectRef, _ action: GitAction, expected: GitExpectation?) async throws -> GitReply
}

extension ChangesBackend {
    public func gitAction(_ ref: ProjectRef, _ action: GitAction) async throws -> GitReply {
        try await gitAction(ref, action, expected: nil)
    }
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
    func runGit(_ ref: ProjectRef, _ action: GitAction, expected: GitExpectation? = nil) async -> GitReply? {
        guard canWriteGit, project.ref == ref, !project.working, let backend = changesBackend else { return nil }
        switch action {
        case .sync, .pullRequest, .commit(_, push: true):
            guard canPushGit else { project.problem = .pushOff; return nil }
        default: break
        }
        if case .commit(let message, _) = action, message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            project.problem = .emptyMessage
            return nil
        }
        project.setRunning(ref, true)
        project.problem = nil
        var reply: GitReply?
        var failure: GitFailure?
        do {
            reply = try await backend.gitAction(ref, action, expected: expected)
        } catch {
            failure = error as? GitFailure ?? .other("Git could not finish.")
        }
        project.setRunning(ref, false)
        // Another project is open now: nothing of this answer belongs to it.
        guard project.ref == ref else { return nil }
        if reply?.pending == true { project.problem = .pending }
        if let failure { project.problem = failure }
        await loadChanges(ref)
        // The commit sheet now shows why it was refused; the next tap confirms what is there now.
        if failure != nil, project.ref == ref { project.commitSeen = project.git.value }
        return project.ref == ref ? reply : nil
    }

    /// Reads the branch again, right before a push is asked about or sent.
    private func readBranch(_ ref: ProjectRef) async -> GitStatus? {
        guard let backend = changesBackend else { return nil }
        project.setRunning(ref, true)
        let git = try? await backend.projectGit(ref)
        project.setRunning(ref, false)
        guard project.ref == ref else { return nil }
        if let git { project.git = .value(git) } else { project.problem = .offline }
        return git
    }

    private func readChanges(_ ref: ProjectRef) async -> ProjectChanges? {
        guard let backend = changesBackend else { return nil }
        project.setRunning(ref, true)
        let changes = try? await backend.projectChanges(ref)
        project.setRunning(ref, false)
        guard project.ref == ref else { return nil }
        if let changes {
            project.changes = .value(changes)
            project.marks = changes.marks
        } else {
            project.problem = .offline
        }
        return changes
    }

    /// Asks before something leaves the computer, about the branch as it is now.
    func askPush(_ ref: ProjectRef, _ step: PushStep) async {
        guard canPushGit, project.ref == ref, !project.working else { return }
        project.problem = nil
        guard let git = await readBranch(ref) else { return }
        guard let next = step.on(git) else { return nothingLeft(step) }
        project.asked = git
        project.askedAgain = false
        project.sheet = .confirm(next)
    }

    private func nothingLeft(_ step: PushStep) {
        project.sheet = nil
        project.problem = step == .commitAndPush && project.git.value?.detached != true ? .noRemote : .other("The branch changed on \(computer.name). There is nothing to send like this now.")
    }

    /// What a confirmed push does. It goes only if the branch is still what the question named; otherwise it asks again.
    func push(_ ref: ProjectRef, _ step: PushStep) async {
        guard canPushGit, project.ref == ref, !project.working, let asked = project.asked ?? project.git.value else { return }
        project.problem = nil
        guard let git = await readBranch(ref) else { return }
        guard let next = step.on(git) else { return nothingLeft(step) }
        guard next == step, git.pushesTheSame(as: asked) else {
            project.asked = git
            project.askedAgain = true
            project.sheet = .confirm(next)
            return
        }
        var expected = git.expectation
        // Whether something new is staged decides whether this is the first try again, so it is read now too.
        if step == .commitAndPush {
            guard let changes = await readChanges(ref) else { return }
            expected?.staged = !changes.committed.isEmpty
        }
        project.sheet = nil
        switch step {
        case .commitAndPush:
            if let reply = await runGit(ref, .commit(message: project.message, push: true), expected: expected), !reply.pending {
                project.message = ""
                succeeded = "Committed and pushed"
                toast = succeeded
            }
        case .sync, .publish:
            if let reply = await runGit(ref, .sync, expected: git.expectation), !reply.pending {
                succeeded = step == .sync ? "Synced" : "Branch published"
                toast = succeeded
            }
        case .pullRequest:
            if let reply = await runGit(ref, .pullRequest, expected: git.expectation), !reply.pending {
                succeeded = "Pull request created"
                toast = succeeded
            }
        }
    }
}
