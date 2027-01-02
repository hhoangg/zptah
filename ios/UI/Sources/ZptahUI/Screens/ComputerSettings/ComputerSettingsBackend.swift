import Foundation

/// What the computer settings pages ask for. Only what the desktop lets a remote device see or change.
@MainActor public protocol ComputerSettingsBackend: Backend {
    /// Tells one computer's choices on this phone from another's.
    var computerKey: String { get }
    /// Confirming and revoking a device need a passkey check, which the released app cannot make yet.
    var canUsePasskeyForDevices: Bool { get }

    func computerSummary() async -> ComputerSummary
    func devices() async throws -> DeviceList
    func confirm(device: DeviceAccess) async throws
    func deny(device: DeviceAccess) async throws
    func revoke(device: DeviceAccess) async throws
    /// Takes Control from this phone. Only the computer can give it back.
    func lowerToReadOnly() async throws
    /// `refresh` asks the providers again; it needs Control.
    func usageAccounts(refresh: Bool) async throws -> [UsageAccount]
    func updateStatus() async throws -> UpdateStatus
    func update(confirmed: Bool) async throws -> UpdateAnswer
    func reconnect()
    /// The computer forgets this phone.
    func forgetComputer() async throws
    /// Takes the computer out of the account.
    func revokeComputer() async throws
    func diagnostics() async -> BugReport.Diagnostics
    /// `nil` where the phone is not shown them.
    func integrations() async throws -> Integrations?
}

extension AppStore {
    public var computerSettingsBackend: (any ComputerSettingsBackend)? { backend as? any ComputerSettingsBackend }

    /// One change at a time; a second tap while it runs does nothing.
    func computerChange(_ done: String? = nil, _ action: @escaping (any ComputerSettingsBackend) async throws -> Void) {
        let state = computerSettings
        guard !state.busy, let backend = computerSettingsBackend else { return }
        state.busy = true
        Task {
            defer { state.busy = false }
            do {
                try await action(backend)
                state.sheet = nil
                state.revision += 1
                if let done { succeeded = done; toast = done }
            } catch {
                state.sheet = nil
                toast = error.localizedDescription
            }
        }
    }
}
