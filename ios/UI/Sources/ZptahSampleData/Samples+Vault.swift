import Foundation
import ZptahUI

/// An invented vault. Every value is plainly fake.
extension Samples {
    static let vaultValue = "example-value-not-real-123"

    static let vault: [VaultEntry] = [
        VaultEntry(id: "vault-staging", name: "Staging admin", origin: "https://staging.example", username: "admin", note: "Use this for the staging site only. The site restarts at 8:00."),
        VaultEntry(id: "vault-shop", name: "Test shop login", origin: "https://shop.example", username: "tester"),
        VaultEntry(id: "vault-news", name: "Newsletter tool", origin: "https://mail.example", username: "editor"),
        VaultEntry(id: "vault-recovery", name: "Mailbox recovery code"),
        VaultEntry(id: "vault-registry", name: "Package registry", origin: "https://registry.example", username: "build"),
        VaultEntry(id: "vault-stats", name: "Analytics", origin: "https://stats.example", username: "viewer"),
    ]
}

extension SampleBackend: VaultBackend {
    public var canUsePasskeyForVault: Bool { vaultHasPasskey }

    public func vaultEntries() async throws -> [VaultEntry] {
        if screen == "s110" { try await Task.sleep(for: .seconds(3600)) }
        return screen == "s109" ? [] : vaultStored
    }

    public func addVaultEntry(_ draft: VaultDraft) async throws {
        try await Task.sleep(for: delayForVault)
        guard !vaultStored.contains(where: { $0.name == draft.name }) else { throw VaultError(.field(VaultFieldErrors(name: "taken"))) }
        vaultValues["vault-\(vaultStored.count + 1)"] = draft.value
        vaultStored.append(VaultEntry(id: "vault-\(vaultStored.count + 1)", name: draft.name, origin: draft.origin, username: draft.username, note: draft.note))
    }

    public func updateVaultEntry(_ entry: VaultEntry, to draft: VaultDraft) async throws {
        try await Task.sleep(for: delayForVault)
        guard let at = vaultStored.firstIndex(where: { $0.id == entry.id }) else { throw VaultError(.gone) }
        vaultStored[at] = VaultEntry(id: entry.id, name: draft.name, origin: draft.origin, username: draft.username, note: draft.note)
    }

    public func revealVaultEntry(_ entry: VaultEntry) async throws -> VaultSecret {
        try await Task.sleep(for: delayForVault)
        return vaultValues[entry.id] ?? VaultSecret(Samples.vaultValue)
    }

    public func removeVaultEntry(_ entry: VaultEntry) async throws {
        try await Task.sleep(for: delayForVault)
        vaultStored.removeAll { $0.id == entry.id }
    }

    /// The states of 4.1 and 4.2.
    func showVault(_ screen: String) -> Bool {
        let vault = store.vault
        let staging = Samples.vault[0]
        func list(_ entries: [VaultEntry]? = Samples.vault) {
            vaultStored = entries ?? []
            vault.list = entries.map { .loaded($0) } ?? .loading
            store.tab = .settings
            store.path = [.vault(.list)]
        }
        func page(_ page: VaultRoute) {
            list()
            store.path = [.vault(.list), .vault(page)]
        }
        func form(_ route: VaultRoute, _ draft: VaultDraft) {
            page(route)
            vault.begin(nil)
            vault.draft = draft
        }
        let filled = VaultDraft(name: "Staging admin", value: "not-real-123", origin: "https://staging.example", username: "admin")
        let editing = VaultDraft(name: "Staging admin", origin: "https://staging.example", username: "admin", note: "Staging site only.")
        var changed = editing
        changed.value = VaultSecret("not-real-123")
        switch screen {
        case "s80": list()
        case "s81": page(.entry(id: staging.id))
        case "s99":
            list()
            vault.query = "sta"
            vault.scrollTo = "search"
        case "s100":
            list()
            vault.query = "printer"
            vault.scrollTo = "search"
        case "s101":
            page(.entry(id: staging.id))
            vault.sheet = .passkey(id: staging.id, use: .show)
        case "s102":
            page(.entry(id: staging.id))
            vault.show(VaultSecret(Samples.vaultValue), of: staging.id)
        case "s103":
            page(.entry(id: staging.id))
            store.copyVaultValue(VaultSecret(Samples.vaultValue))
        case "s109": list([])
        case "s110": list(nil)
        case "s111":
            list(nil)
            store.computer.status = .offline
        case "s112":
            list(nil)
            store.computer.canControl = false
        case "s113":
            list()
            store.showsStateGallery = true
        case "s104":
            form(.add, filled)
            vault.scrollTo = "username-focus"
        case "s105":
            form(.add, VaultDraft(name: "Staging admin", value: "not-real-123", username: "admin", note: "Staging site only."))
                    case "s106": form(.edit(id: staging.id), editing)
        case "s107":
            form(.add, VaultDraft(name: "Staging admin", value: "not-real-123", origin: "staging example/login"))
            vault.errors = VaultFieldErrors(name: "A vault entry named Staging admin already exists.", value: "At most 8192 bytes.", origin: VaultFieldErrors.siteForm)
        case "s108":
            page(.entry(id: staging.id))
            vault.sheet = .delete(id: staging.id)
        case "s290":
            form(.edit(id: staging.id), changed)
            vault.sheet = .confirmChange(id: staging.id)
        case "s291":
            form(.add, filled)
            vault.saving = true
        case "s292":
            list(Array(Samples.vault.prefix(4)))
            store.showsStateGallery = true
            vault.scrollTo = "toasts"
        case "s293":
            var draft = VaultDraft(origin: "https://github.io", username: "a very long user name that goes on and on and on", note: "A long note that goes on and on and on and on and on and on")
            draft.username += String(repeating: "x", count: 480)
            draft.note += String(repeating: ".", count: 2140 - draft.note.count)
            form(.add, draft)
            var errors = VaultFieldErrors.check(draft, adding: true)
            errors.origin = VaultFieldErrors.sharedSite
            vault.errors = errors
        case "s294":
            form(.edit(id: staging.id), changed)
            store.showsStateGallery = true
        case "s295":
            form(.edit(id: staging.id), changed)
            vault.sheet = .leave
        case "s296":
            page(.entry(id: staging.id))
            vault.problem = .offline
            vault.sheet = .delete(id: staging.id)
        default: return false
        }
        return true
    }
}
