import SwiftUI

/// The sheets of the vault (S101, S108, S290, S295, S296). Nothing here shows a value.
struct VaultSheetView: View {
    let store: AppStore
    let sheet: VaultSheet

    private var vault: VaultState { store.vault }
    private var computer: String { store.computer.name }

    var body: some View {
        switch sheet {
        case .passkey(let id, let use): passkey(id, use)
        case .delete(let id): delete(id)
        case .confirmChange(let id): confirmChange(id)
        case .leave: leave
        case .control: control
        }
    }

    @ViewBuilder private func passkey(_ id: String, _ use: VaultSheet.Use) -> some View {
        if let entry = vault.entry(id) {
            ConfirmSheet(
                icon: .fingerprint, color: Tone.accent, fill: Tone.accentFill, title: "Confirm it is you",
                message: "Use your passkey to reveal the value\nof \(HiddenText.name(entry.name)). It asks every time."
            ) {
                EmptyView()
            } buttons: {
                primary("Continue with passkey") {
                    vault.sheet = nil
                    Task { await store.takeVaultValue(entry, use: use) }
                }
                secondary("Cancel")
            }
        }
    }

    @ViewBuilder private func delete(_ id: String) -> some View {
        if let entry = vault.entry(id) {
            ConfirmSheet(
                icon: .trash, color: Tone.danger, fill: Tone.dangerFill, title: "Delete \(HiddenText.name(entry.name))?",
                message: "Monos can no longer use it.\nThis cannot be undone."
            ) {
                if let problem = vault.problem {
                    let notice = VaultNotice.of(problem, computer: computer, saving: false)
                    Banner(icon: .warning, title: "Not deleted", subtitle: problem == .offline ? "The connection was lost. Try again." : notice.subtitle, style: .danger)
                        .multilineTextAlignment(.leading)
                        .padding(.top, 14)
                }
            } buttons: {
                Button { Task { await store.deleteVaultEntry(entry) } } label: {
                    Label { Text(vault.problem == nil ? "Delete with passkey" : "Try again") } icon: { Icon(vault.problem == nil ? .fingerprint : .refresh, size: 18) }
                }
                .buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
                .disabled(vault.saving || !store.canWriteVault || !store.canUseVaultPasskey)
                secondary("Keep it")
            }
        }
    }

    @ViewBuilder private func confirmChange(_ id: String) -> some View {
        if let entry = vault.entry(id) {
            let value = !vault.draft.value.isEmpty
            let origin = vault.draft.origin.trimmingCharacters(in: .whitespacesAndNewlines)
            let site = origin != entry.origin
            let what = value && site ? "value and site" : value ? "value" : "site"
            let shownSite = origin.isEmpty ? "No site" : HiddenText.name(origin)
            ConfirmSheet(
                icon: .fingerprint, color: Tone.accent, fill: Tone.accentFill, title: "Save the new \(what)?",
                message: (site ? "New site: \(shownSite)\n" : "") + "Use your passkey. The old \(what) \(value && site ? "are" : "is") replaced\nand \(computer) shows a notice."
            ) {
                EmptyView()
            } buttons: {
                primary("Save with passkey") {
                    vault.sheet = nil
                    Task { await store.saveVaultForm(editing: entry) }
                }
                secondary("Go back")
            }
        }
    }

    private var leave: some View {
        ConfirmSheet(
            icon: .edit, color: Tone.text, fill: Tone.raised, title: "Leave without saving?",
            message: "What you typed is not kept,\nthe value included."
        ) {
            EmptyView()
        } buttons: {
            Button("Keep editing") { vault.sheet = nil }.buttonStyle(PillButtonStyle(height: 50))
            Button("Leave") { store.closeVaultForm() }.buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
        }
    }

    private var control: some View {
        ConfirmSheet(
            icon: .shield, color: Tone.accent, fill: Tone.accentFill, title: "How to get Control",
            message: "Open zptah on \(computer) and give this phone Control."
        ) {
            EmptyView()
        } buttons: {
            secondary("Close")
        }
    }

    private func primary(_ title: String, _ run: @escaping () -> Void) -> some View {
        Button(action: run) { Label { Text(title) } icon: { Icon(.fingerprint, size: 18) } }
            .buttonStyle(PillButtonStyle(height: 50))
            .disabled(!store.canWriteVault)
    }

    private func secondary(_ title: String) -> some View {
        Button(title) { vault.sheet = nil; vault.problem = nil }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
    }
}
