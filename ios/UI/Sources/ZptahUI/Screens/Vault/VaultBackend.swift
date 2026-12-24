import Foundation

/// What the vault pages ask of the computer. Every call needs Control; revealing, removing and changing a value or
/// site also need a passkey ticket, which only a backend with `canUsePasskeyForVault` can get.
@MainActor public protocol VaultBackend: Backend {
    var canUsePasskeyForVault: Bool { get }
    func vaultEntries() async throws -> [VaultEntry]
    func addVaultEntry(_ draft: VaultDraft) async throws
    /// Sends only what differs from `entry`; an empty value keeps the current one.
    func updateVaultEntry(_ entry: VaultEntry, to draft: VaultDraft) async throws
    func revealVaultEntry(_ entry: VaultEntry) async throws -> VaultSecret
    func removeVaultEntry(_ entry: VaultEntry) async throws
}

extension AppStore {
    public var vaultBackend: (any VaultBackend)? { backend as? any VaultBackend }

    /// Reads the list again. A device that may only read asks for nothing.
    func loadVault() async {
        guard computer.status == .online, computer.canControl, let backend = vaultBackend else { return }
        let generation = vault.listGeneration
        do {
            let entries = try await backend.vaultEntries()
            guard generation == vault.listGeneration else { return }
            vault.list = .loaded(entries)
        } catch {
            guard generation == vault.listGeneration else { return }
            // A list that is on screen stays through a failed read.
            if case .loaded = vault.list { return }
            vault.list = .failed((error as? VaultError)?.failure ?? .unreadable)
        }
    }
}
