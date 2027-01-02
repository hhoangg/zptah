import SwiftUI

/// Adding (S104, S105) and editing (S106) an entry, with what is wrong (S107, S293), saving (S291) and what did not
/// work (S294). Leaving with something typed asks first (S295).
struct VaultFormScreen: View {
    let store: AppStore
    /// `nil` adds one.
    let id: String?
    @State private var keyboard = false
    @Environment(\.dismiss) private var dismiss

    private var vault: VaultState { store.vault }
    private var entry: VaultEntry? {
        guard let id else { return nil }
        if case .loaded = vault.list { return vault.entry(id) }
        // The list went with the link: the page keeps what it opened with.
        return vault.editing
    }
    private var adding: Bool { id == nil }
    /// A changed value or site needs a passkey; without one those boxes are off.
    private var locked: Bool { !adding && !store.canUseVaultPasskey }

    var body: some View {
        let dirty = vault.draft.differs(from: entry)
        Page(
            title: adding ? "Add an entry" : "Edit \(entry?.name ?? "entry")",
            back: dirty || vault.saving ? { if !vault.saving { vault.sheet = .leave } } : nil
        ) {
            form
        } footer: {
            buttons
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in keyboard = true }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in keyboard = false }
    }

    private func binding(_ key: WritableKeyPath<VaultDraft, String>) -> Binding<String> {
        Binding(get: { vault.draft[keyPath: key] }, set: { vault.draft[keyPath: key] = $0 })
    }

    @ViewBuilder private var form: some View {
        let errors = vault.errors
        VStack(alignment: .leading, spacing: 14) {
            if !store.canWriteVault { VaultUnavailable(computer: store.computer) }
            if store.showsStateGallery, !adding {
                gallery
            } else if let problem = vault.problem {
                VaultBanner(notice: .of(problem, computer: store.computer.name, saving: true)) { store.submitVaultForm(editing: entry) }
            } else if errors.name?.contains("already exists") == true {
                VaultBanner(notice: .of(.field(errors), computer: store.computer.name, saving: true))
            }
            Group {
                LabeledField(placeholder: "", label: "Name", text: binding(\.name), error: errors.name).id("name")
                SecretField(
                    label: "Value",
                    secret: Binding(get: { vault.draft.value }, set: { vault.draft.value = $0 }),
                    hint: vault.saving ? "Sent encrypted to \(store.computer.name)." : adding ? "A password, recovery code or any other secret." : locked ? "Changing the value needs your passkey. Change it on \(store.computer.name)." : "Leave empty to keep the current value.",
                    error: errors.value
                )
                .disabled(locked)
                LabeledField(placeholder: "", label: "Site (optional)", text: binding(\.origin), hint: locked ? "Changing the site needs your passkey too." : adding && !vault.saving ? "Monos type the value only on this site." : nil, error: errors.origin, verbatim: true)
                    .disabled(locked)
                LabeledField(placeholder: "", label: "Username (optional)", text: binding(\.username), error: errors.username, verbatim: true, autofocus: vault.scrollTo == "username-focus").id("username")
                if !vault.saving || !vault.draft.note.isEmpty {
                    VStack(alignment: .leading, spacing: 7) {
                        LabeledField(placeholder: "", label: "Note (optional)", text: binding(\.note), error: errors.note, multiline: true)
                        // Also beside an error and when editing: a changed password may well end up here.
                        Text("Every Mono can read the note: never put a secret or a recovery code in it.").type(.meta, Tone.muted)
                    }
                }
                if adding, vault.draft.origin.trimmed.isEmpty, !vault.draft.value.isEmpty, errors.isEmpty, !vault.saving {
                    Banner(icon: .info, title: "No site, no typing", subtitle: "Monos skip it. You can still reveal it.", style: .info)
                }
                if !adding, !locked {
                    Text("A new value or site asks for your passkey.").type(.meta, Tone.muted)
                }
            }
            .disabled(vault.saving || !store.canWriteVault)
        }
    }

    private var buttons: some View {
        VStack(spacing: 10) {
            Button(vault.saving ? "Saving…" : adding ? "Add" : "Save") { store.submitVaultForm(editing: entry) }
                .buttonStyle(PillButtonStyle(height: 50))
                .disabled(!store.canWriteVault || (!adding && entry == nil))
                .opacity(vault.saving ? 0.7 : 1)
                .allowsHitTesting(!vault.saving)
            if !keyboard, !vault.saving {
                Button("Cancel") { if vault.draft.differs(from: entry) { vault.sheet = .leave } else { store.closeVaultForm(); } }
                    .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
        }
        .padding(.horizontal, Metric.margin)
        .padding(.bottom, keyboard ? 14 : 0)
        .padding(.top, 8)
        .background(Tone.background)
    }

    /// S294, the sample app only.
    @ViewBuilder private var gallery: some View {
        VStack(spacing: 10) {
            ForEach(Array([VaultFailure.offline, .passkeyCancelled, .gone, .full, .lostControl].enumerated()), id: \.offset) { _, failure in
                VaultBanner(notice: .of(failure, computer: store.computer.name, saving: true)) {}
            }
        }
        Text("Each one shows alone, above the form.").type(.meta, Tone.muted)
    }
}
