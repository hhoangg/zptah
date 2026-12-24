import SwiftUI

/// What the vault pages do, and where the result goes. A value is only ever passed from the computer to the screen or
/// the clipboard here.
extension AppStore.Route {
    var isVaultForm: Bool {
        switch self {
        case .vault(.add), .vault(.edit): true
        default: false
        }
    }
}

extension AppStore {
    /// Whether a vault page is on screen, so the app switcher's picture has to be covered.
    var showsVault: Bool {
        path.contains { if case .vault = $0 { true } else { false } }
    }

    /// Where a settings row leads: its page once it is built, otherwise the note that it comes later.
    func settingsRoute(_ title: String) -> Route {
        title == SettingsPage.vault.title && vaultBackend != nil ? .vault(.list) : .upcoming(title)
    }

    var canWriteVault: Bool { computer.status == .online && computer.canControl && vaultBackend != nil }
    var canUseVaultPasskey: Bool { vaultBackend?.canUsePasskeyForVault == true }

    /// The bottom of a toast: the vault's pages have no bar under it.
    var toastInset: CGFloat {
        if path.isEmpty { return Metric.tabBarHeight + 12 }
        if case .vault = path.last { return 10 }
        return 76
    }

    func vaultSheetHeight(_ sheet: VaultSheet) -> CGFloat {
        switch sheet {
        case .passkey, .confirmChange: 420
        case .delete: vault.problem == nil ? 430 : 500
        case .leave: 400
        case .control: 360
        }
    }

    func openVaultForm(_ entry: VaultEntry?) {
        vault.begin(entry)
        path.append(.vault(entry.map { .edit(id: $0.id) } ?? .add))
    }

    private func say(_ words: String, mark: IconName? = nil) {
        toastMark = mark.map { (words, $0) }
        succeeded = mark == nil ? words : nil
        toast = words
    }

    /// Asks for the value (the backend asks for the passkey first), then shows it on its entry's page or copies it.
    func takeVaultValue(_ entry: VaultEntry, use: VaultSheet.Use) async {
        guard canWriteVault, canUseVaultPasskey, let backend = vaultBackend else { return }
        vault.problem = nil
        let generation = vault.generation
        do {
            let value = try await backend.revealVaultEntry(entry)
            // Left, locked or switched in the meantime: the value is dropped.
            guard generation == vault.generation, path.last == .vault(.entry(id: entry.id)) else { return }
            switch use {
            case .show: vault.show(value, of: entry.id)
            case .copy: copyVaultValue(value)
            }
        } catch {
            guard generation == vault.generation else { return }
            vault.problem = (error as? VaultError)?.failure ?? .unreadable
        }
    }

    public func copyVaultValue(_ value: VaultSecret) {
        VaultClipboard.copy(value)
        say("Copied. Clipboard clears in 30 s", mark: .timer)
    }

    /// The form's button. A changed value or site asks for the passkey first.
    func submitVaultForm(editing entry: VaultEntry?) {
        guard !vault.saving, canWriteVault else { return }
        vault.errors = VaultFieldErrors.check(vault.draft, adding: entry == nil)
        if vault.valueCleared, vault.draft.value.isEmpty { vault.errors.value = "The value was cleared. Type it again." }
        guard vault.errors.isEmpty else { return }
        if let entry {
            guard vault.draft.differs(from: entry) else { closeVaultForm(); return }
            if vault.draft.needsPasskey(over: entry) {
                // Without a passkey these two boxes are off; nothing else can have changed them.
                guard canUseVaultPasskey else { return }
                vault.sheet = .confirmChange(id: entry.id)
                return
            }
        }
        Task { await saveVaultForm(editing: entry) }
    }

    func saveVaultForm(editing entry: VaultEntry?) async {
        guard !vault.saving, canWriteVault, let backend = vaultBackend else { return }
        let draft = vault.draft
        vault.saving = true
        vault.problem = nil
        do {
            if let entry { try await backend.updateVaultEntry(entry, to: draft) } else { try await backend.addVaultEntry(draft) }
            closeVaultForm()
            await loadVault()
            say("\(draft.name.trimmed) \(entry == nil ? "added" : "saved")")
        } catch {
            vault.saving = false
            // The form is kept, so nothing has to be typed again.
            let failure = (error as? VaultError)?.failure ?? .notSaved
            guard case .field(var errors) = failure else {
                vault.problem = failure
                // The list says whether it arrived.
                if failure == .maybeSaved { await loadVault() }
                return
            }
            if errors.name != nil { errors.name = "A vault entry named \(draft.name.trimmed) already exists." }
            vault.errors = errors
        }
    }

    /// Leaves the form, wherever it is in the path; what was typed goes with it.
    func closeVaultForm() {
        vault.sheet = nil
        if path.contains(where: \.isVaultForm) { path.removeAll(where: \.isVaultForm) }
        vault.endForm()
    }

    func deleteVaultEntry(_ entry: VaultEntry) async {
        guard canWriteVault, canUseVaultPasskey, let backend = vaultBackend, !vault.saving else { return }
        vault.saving = true
        vault.problem = nil
        defer { vault.saving = false }
        do {
            try await backend.removeVaultEntry(entry)
            vault.sheet = nil
            path.removeAll { $0 == .vault(.entry(id: entry.id)) }
            await loadVault()
            say("\(entry.name) deleted", mark: .trash)
        } catch {
            vault.problem = (error as? VaultError)?.failure ?? .unreadable
        }
    }
}
