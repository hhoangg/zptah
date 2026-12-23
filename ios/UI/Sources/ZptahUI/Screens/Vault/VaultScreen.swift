import SwiftUI

/// The vault of the computer: its entries without their values (S80), search (S99, S100), and the states empty,
/// loading, offline, read-only and failed (S109 to S113).
struct VaultScreen: View {
    let store: AppStore
    @FocusState private var searching: Bool

    private static let intro = "Secrets every Mono can use. Monos type them into pages without seeing them. Only you can reveal a value."

    private var vault: VaultState { store.vault }
    private var online: Bool { store.computer.status == .online }

    var body: some View {
        // With entries to search, the field stays put and only the rows scroll: inside a scroll view the keyboard
        // would push it under the header.
        Page(title: "Vault", subtitle: store.computer.name, action: add, scrolls: !listing) {
            if store.showsStateGallery, vault.scrollTo != "toasts" {
                gallery
            } else if !online {
                offline
            } else if !store.computer.canControl {
                readOnly
            } else {
                content
            }
        }
        .task(id: online) { await store.loadVault() }
        // Nothing of the vault is kept for later.
        .onChange(of: online) { if !online { vault.list = .loading } }
    }

    private var listing: Bool {
        online && store.computer.canControl && !vault.entries.isEmpty && !(store.showsStateGallery && vault.scrollTo != "toasts")
    }

    private var add: (icon: IconName, label: String, run: () -> Void)? {
        guard store.canWriteVault else { return nil }
        return (.add, "Add an entry", { store.openVaultForm(nil) })
    }

    @ViewBuilder private var content: some View {
        switch vault.list {
        case .loading:
            intro
            search.disabled(true).padding(.top, 14)
            VStack(spacing: 0) {
                RowGroup([0, 1, 2, 3, 4, 5], id: \.self) { _ in SkeletonRow(dot: 32) }
            }
            .padding(.top, 14)
            .accessibilityElement()
            .accessibilityLabel("Loading the vault")
        case .failed(let failure):
            VaultBanner(notice: .of(failure, computer: store.computer.name, saving: false))
            retry.padding(.top, 12)
        case .loaded(let entries):
            if entries.isEmpty {
                EmptyState(icon: .key, title: "The vault is empty", message: "Save a password or code once and every Mono can type it without seeing it.", spacing: 10, width: 312)
                    .padding(.top, 73)
                Button { store.openVaultForm(nil) } label: { Label { Text("Add an entry") } icon: { Icon(.add, size: 18) } }
                    .buttonStyle(PillButtonStyle(height: 50))
                    .padding(.top, 24)
            } else {
                list(entries)
            }
        }
    }

    @ViewBuilder private func list(_ entries: [VaultEntry]) -> some View {
        let query = vault.query.trimmingCharacters(in: .whitespaces)
        let shown = entries.filter { $0.matches(query) }
        let isSearching = searching || !query.isEmpty
        VStack(alignment: .leading, spacing: 0) {
            if !isSearching { intro }
            search.padding(.top, isSearching ? 0 : 14)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if query.isEmpty {
                        rows(shown).padding(.top, 14)
                    } else if shown.isEmpty {
                        nothing(query)
                    } else {
                        heading(Format.plural(shown.count, "result")).padding(.top, 16)
                        rows(shown).padding(.top, 8)
                    }
                    if store.showsStateGallery {
                        toasts
                    } else if !isSearching {
                        footnote.padding(.top, 18)
                    }
                }
                .padding(.bottom, 24)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .padding(.top, -2)
    }

    @ViewBuilder private func nothing(_ query: String) -> some View {
        EmptyState(icon: .search, iconColor: Tone.muted, title: "Nothing for “\(query)”", message: "Search looks at names, sites and usernames, never at values.", spacing: 10, width: 260)
            .padding(.top, 30)
        Button { store.openVaultForm(nil) } label: { Label { Text("Add an entry") } icon: { Icon(.add, size: 18) } }
            .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            .padding(.top, 20)
    }

    private var footnote: some View {
        Text(store.canUseVaultPasskey
            ? "Values are kept encrypted on the computer. Revealing one asks for your passkey each time."
            : "Values are kept encrypted on the computer. Revealing one needs your passkey, which this app cannot use yet.")
            .type(.meta, Tone.muted)
    }

    private var intro: some View { Text(Self.intro).type(.labelRegular, Tone.muted).fixedSize(horizontal: false, vertical: true) }

    private var search: some View {
        SearchField(placeholder: "Search by name, site or username", text: Binding(get: { vault.query }, set: { vault.query = $0 }), focus: $searching)
            .task {
                guard vault.scrollTo == "search" else { return }
                try? await Task.sleep(for: .milliseconds(600))
                searching = true
            }
    }

    private func rows(_ entries: [VaultEntry]) -> some View {
        RowGroup(entries) { entry in
            Button { store.path.append(.vault(.entry(id: entry.id))) } label: {
                ListRow(icon: entry.origin.isEmpty ? .lock : .key, title: entry.name, subtitle: entry.subtitle)
            }
            .buttonStyle(RowButtonStyle())
        }
    }

    private var retry: some View {
        Button { Task { vault.list = .loading; await store.loadVault() } } label: { Label { Text("Try again") } icon: { Icon(.refresh, size: 18) } }
            .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
    }

    /// S111: nothing of the vault is stored on the phone.
    @ViewBuilder private var offline: some View {
        Button { Task { await store.backend?.refresh(); await store.loadVault() } } label: {
            Banner(icon: .computerOff, title: "\(store.computer.name) is offline", subtitle: "The vault opens when it is back.", style: .danger, action: "Retry")
        }
        .buttonStyle(PressableStyle())
        EmptyState(icon: .computerOff, iconColor: Tone.muted, title: "The vault stays on the computer", message: "Nothing from it is saved on this phone, so there is no offline copy to show.", spacing: 10, width: 300)
            .padding(.top, 61)
        Button { Task { await store.backend?.refresh(); await store.loadVault() } } label: { Label { Text("Try again") } icon: { Icon(.refresh, size: 18) } }
            .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            .padding(.top, 24)
    }

    /// S112.
    @ViewBuilder private var readOnly: some View {
        EmptyState(icon: .lock, iconColor: Tone.muted, title: "This phone can only read", message: "Open the vault from a device\nwith Control.", spacing: 10, width: 300)
            .padding(.top, 83)
        Button { vault.sheet = .control } label: { Label { Text("How to get Control") } icon: { Icon(.shield, size: 18) } }
            .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            .padding(.top, 24)
    }

    /// S292, the sample app only: the three ways a change is reported.
    private var toasts: some View {
        VStack(spacing: 10) {
            Text("Shown for a few seconds, one at a time").type(.meta, Tone.muted).frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 4)
            Toast(text: "Staging admin added", done: true)
            Toast(text: "Staging admin saved", done: true)
            Toast(text: "Staging admin deleted", icon: .trash)
        }
        .padding(.top, 18)
    }

    private func heading(_ text: String) -> some View {
        Text(text).type(.metaMedium, Tone.muted).padding(.leading, 4).accessibilityAddTraits(.isHeader)
    }

    /// S113, the sample app only: each banner shows alone in real use.
    @ViewBuilder private var gallery: some View {
        heading("After Reveal, Copy, Save or Delete")
        VStack(spacing: 12) {
            ForEach([VaultFailure.passkeyCancelled, .rateLimited, .gone], id: \.title) { VaultBanner(notice: .of($0, computer: store.computer.name, saving: false)) }
        }
        .padding(.top, 8)
        heading("Instead of the list").padding(.top, 20)
        VStack(spacing: 12) {
            ForEach([VaultFailure.updateNeeded, .unreadable], id: \.title) { VaultBanner(notice: .of($0, computer: store.computer.name, saving: false)) }
        }
        .padding(.top, 8)
        retry.padding(.top, 12)
    }
}

private extension VaultFailure {
    var title: String { VaultNotice.of(self, computer: "", saving: false).title }
}
