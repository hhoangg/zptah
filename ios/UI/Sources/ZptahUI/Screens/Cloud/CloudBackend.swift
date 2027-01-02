import Foundation

/// What the cloud pages ask for. Starting, resuming, retrying, keeping and moving can bill: each is one call for one
/// tap, never repeated by the app.
@MainActor public protocol CloudBackend: Backend {
    /// Whether this computer has a cloud to show.
    var offersCloud: Bool { get }
    var canMoveSessions: Bool { get }
    /// No computer can be asked to forget a move it waits to confirm.
    var canWithdrawMove: Bool { get }

    func cloudInstances() async throws -> CloudList
    /// The computer's warning, if it has one.
    func stop(instance: CloudInstance) async throws -> String?
    /// The computer's warning, if it has one.
    func stop(session: String) async throws -> String?
    func resume(session: String) async throws
    func retryStart(session: String) async throws
    func keepRunning(session: String) async throws
    func moveToCloud(session: String, kind: String?) async throws
    func cancelMove(session: String) async throws
    func moveToLocal(session: String) async throws
    /// Takes the "confirm on the computer" or "move asked" card off the chat. Nothing is asked of the computer.
    func forgetMove(session: String)
    func cloudSettings() async throws -> CloudSettingsInfo
    func change(_ change: CloudSettingsChange) async throws -> CloudSettingsInfo
    func removalPlan(account: CloudSettingsInfo.Account) async throws -> RemovalPlan
    /// A new plan when what it touches changed meanwhile: nothing was removed then.
    func remove(_ plan: RemovalPlan, deleteSandboxes: Bool) async throws -> RemovalPlan?
}

extension AppStore {
    public var cloudBackend: (any CloudBackend)? { backend as? any CloudBackend }

    /// One change at a time; a second tap while it runs does nothing.
    func cloudChange(_ action: @escaping (any CloudBackend) async throws -> Void) {
        let state = cloud
        guard !state.busy, let backend = cloudBackend else { return }
        guard canAnswerNow else { toast = "\(computer.name) cannot be changed from here now"; return }
        state.busy = true
        state.problem = nil
        let asked = state.sheet?.id
        Task {
            defer { state.busy = false }
            do {
                try await action(backend)
                state.revision += 1
            } catch {
                // Only the sheet that asked; another one opened meanwhile stays.
                if state.sheet?.id == asked { state.sheet = nil }
                state.problem = error.localizedDescription
                toast = error.localizedDescription
                // It may have been done all the same: the page reads again.
                state.revision += 1
            }
        }
    }
}
