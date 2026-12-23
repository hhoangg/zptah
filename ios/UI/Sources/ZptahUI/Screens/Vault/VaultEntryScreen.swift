import SwiftUI

/// One entry (S81). The value shows as dots until it is revealed with a passkey (S101, S102); copying it asks too
/// and puts it on the clipboard for 30 seconds (S103). It is hidden again when the page goes.
struct VaultEntryScreen: View {
    let store: AppStore
    let id: String

    private var vault: VaultState { store.vault }

    var body: some View {
        let entry = vault.entry(id)
        Page(title: entry?.name ?? "Vault", subtitle: entry == nil ? nil : "Vault", action: edit(entry)) {
            if let entry {
                if let problem = vault.problem, vault.sheet == nil {
                    VaultBanner(notice: .of(problem, computer: store.computer.name, saving: false)).padding(.bottom, 14)
                }
                details(entry)
            } else {
                VaultBanner(notice: .of(.gone, computer: store.computer.name, saving: false))
            }
        }
        .onDisappear { vault.leftEntry() }
    }

    private func edit(_ entry: VaultEntry?) -> (icon: IconName, label: String, run: () -> Void)? {
        guard let entry, store.canWriteVault else { return nil }
        return (.edit, "Edit", { store.openVaultForm(entry) })
    }

    @ViewBuilder private func details(_ entry: VaultEntry) -> some View {
        let shown = vault.revealed?.id == entry.id ? vault.revealed?.value : nil
        let passkey = store.canUseVaultPasskey
        let rows = [
            entry.origin.isEmpty ? nil : (IconName.globe, "Site", entry.site),
            entry.username.isEmpty ? nil : (IconName.user, "Username", entry.username),
        ].compactMap { $0 }
        if !rows.isEmpty {
            RowGroup(rows, id: \.1) { row in
                ListRow(icon: row.0, title: row.1, value: row.2, trailing: .none)
            }
        }
        heading("Value").padding(.top, rows.isEmpty ? 0 : 16)
        value(shown).padding(.top, 8)
        if passkey {
            HStack(spacing: 9) {
                Button(shown == nil ? "Reveal" : "Hide") {
                    if shown == nil { vault.sheet = .passkey(id: entry.id, use: .show) } else { vault.hide() }
                }
                .buttonStyle(PillButtonStyle(variant: .secondary))
                Button("Copy") {
                    if let shown { store.copyVaultValue(shown) } else { vault.sheet = .passkey(id: entry.id, use: .copy) }
                }
                .buttonStyle(PillButtonStyle(variant: .secondary))
            }
            .disabled(!store.canWriteVault)
            .padding(.top, 10)
        } else {
            Text("Showing, copying and deleting need your passkey, which this app cannot use yet. Do it on \(store.computer.name) or in the web app.")
                .type(.meta, Tone.muted).padding(.top, 10).padding(.horizontal, 4)
        }
        if !entry.note.isEmpty {
            heading("Note, every Mono can read it").padding(.top, 18)
            Text(entry.note).type(.labelRegular)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16).padding(.vertical, 14)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
                .padding(.top, 8)
        }
        ListRow(
            icon: entry.origin.isEmpty ? .lock : .shieldCheck,
            title: entry.origin.isEmpty ? "Monos cannot type this" : "Typed only on this site",
            subtitle: entry.origin.isEmpty ? "It has no site" : "Another site asks you first", trailing: .none
        )
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .padding(.top, 18)
        if passkey, store.canWriteVault {
            Button { vault.problem = nil; vault.sheet = .delete(id: entry.id) } label: {
                ListRow(icon: .trash, title: "Delete entry", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none)
            }
            .buttonStyle(RowButtonStyle())
            .background(Tone.surface)
            .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .padding(.top, 18)
        }
        if shown != nil {
            Text("It hides again when you leave this screen.").type(.meta, Tone.muted).padding(.top, 16)
        }
    }

    private func heading(_ text: String) -> some View {
        Text(text).type(.metaMedium, Tone.muted).padding(.leading, 4).accessibilityAddTraits(.isHeader)
    }

    /// The dots say nothing about the value's length. A shown value cannot be selected: copying goes through the
    /// button, which limits the clipboard.
    private func value(_ shown: VaultSecret?) -> some View {
        Group {
            if let shown {
                Text(shown.reveal()).type(.code).privacySensitive()
            } else {
                Text("••••••••••••").type(.row, Tone.muted).accessibilityLabel("Value hidden")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(16)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }
}
