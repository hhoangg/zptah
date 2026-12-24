import Foundation

/// What the account and phone pages ask for: the account at the server, and this phone's own settings.
@MainActor public protocol PreferencesBackend: Backend {
    /// Adding and removing passkeys and replacing recovery codes need a passkey check, which the released app cannot
    /// make yet; their controls are left out without it.
    var canUsePasskeyForAccount: Bool { get }
    /// The server cannot delete accounts yet.
    var canDeleteAccount: Bool { get }
    /// Of this phone's key, as a computer shows it.
    var phoneFingerprint: String? { get }

    func profile() async throws -> AccountProfile
    func setDisplayName(_ name: String) async throws
    func passkeys() async throws -> [PasskeyInfo]
    func addPasskey() async throws
    func renamePasskey(_ id: String, to name: String) async throws
    func removePasskey(_ id: String) async throws
    func replaceRecoveryCodes() async throws
    func signedInClients() async throws -> [SignedInClient]
    func signOut(client id: String) async throws
    func invites() async throws -> InviteList
    func createInvite() async throws -> NewInvite
    func revokeInvite(_ id: String) async throws
    func deleteAccount() async throws

    /// Signs this phone out; everything of the account goes from it.
    func signOut() async
    /// Signs out and makes this phone a new device that every computer has to confirm again.
    func forgetPhone() async

    func alertSettings() async -> AlertSettings
    /// Keeps the choices. Turning alerts on asks iOS when it was not asked yet.
    func setAlerts(_ settings: AlertSettings) async -> AlertSettings
    func openSystemSettings()
    func sendTestAlert() async -> TestAlertResult
    var staysConnected: Bool { get }
    func setStaysConnected(_ on: Bool)
}

extension AppStore {
    public var preferencesBackend: (any PreferencesBackend)? { backend as? any PreferencesBackend }

    /// One change at a time; a second tap while it runs does nothing. Says why it did not work.
    func accountChange(_ done: String? = nil, _ action: @escaping (any PreferencesBackend) async throws -> Void) {
        guard !account.busy, let backend = preferencesBackend else { return }
        account.busy = true
        account.problem = nil
        Task {
            defer { account.busy = false }
            do {
                try await action(backend)
                account.sheet = nil
                if let done {
                    succeeded = done
                    toast = done
                }
            } catch {
                // A form with typed words stays, to say why and be saved again.
                switch account.sheet {
                case .displayName, .passkeyName: break
                default: account.sheet = nil
                }
                account.problem = error.localizedDescription
                toast = error.localizedDescription
            }
        }
    }

    /// Reads what a page shows. What is on screen stays through a failed read.
    func accountRead(_ read: (any PreferencesBackend) async throws -> Void) async {
        guard let backend = preferencesBackend else { return }
        do {
            try await read(backend)
            account.problem = nil
        } catch {
            account.problem = error.localizedDescription
        }
    }
}
