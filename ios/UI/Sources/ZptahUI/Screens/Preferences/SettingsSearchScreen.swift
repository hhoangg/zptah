import SwiftUI

/// S213: a search of the settings by name. Opened by a second tap on the Settings tab; nothing is asked of a computer.
struct SettingsSearchScreen: View {
    let store: AppStore
    @State private var query = ""
    @FocusState private var focused: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let found = SettingsEntry.matching(query, computer: store.computer.name)
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                SearchField(placeholder: "Search settings", text: $query, focus: $focused)
                if !found.isEmpty {
                    RowGroup(found, id: \.title) { entry in
                        Button { open(entry) } label: { ListRow(icon: entry.icon, title: entry.title, value: entry.place) }
                            .buttonStyle(RowButtonStyle())
                    }
                    .padding(.top, 14)
                } else if !query.trimmingCharacters(in: .whitespaces).isEmpty, !store.showsStateGallery {
                    Text("No settings match.").type(.body, Tone.muted).padding(.top, 14)
                }
                if store.showsStateGallery {
                    SectionLabel(title: "When nothing matches").padding(.top, 18)
                    Text("No settings match.").type(.body, Tone.muted)
                }
            }
            .padding(.horizontal, Metric.margin)
            .padding(.top, 8)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
        .scrollDismissesKeyboard(.immediately)
        .background(Tone.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .swipeToGoBack()
        .accessibilityAction(.escape) { dismiss() }
        .onAppear {
            if let draft = store.account.searchDraft { query = draft }
            focused = true
        }
    }

    private func open(_ entry: SettingsEntry) {
        switch entry.target {
        case .page(let page): store.open(page)
        case .security: store.path.append(.preferences(.security))
        }
    }
}

struct SettingsEntry {
    enum Target { case page(SettingsPage), security }

    let title: String
    let icon: IconName
    let place: String
    var words: [String] = []
    let target: Target

    static func matching(_ query: String, computer: String) -> [SettingsEntry] {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else { return [] }
        func matches(_ text: String) -> Bool { text.range(of: query, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
        let all = [
            SettingsEntry(title: "Passkeys", icon: .fingerprint, place: "Security", words: ["login", "sign in"], target: .security),
            SettingsEntry(title: "Recovery codes", icon: .key, place: "Security", words: ["passkey"], target: .security),
            SettingsEntry(title: "Vault", icon: .key, place: computer, words: ["password"], target: .page(.vault)),
            SettingsEntry(title: "Signed-in browsers", icon: .laptop, place: "Security", words: ["sessions", "sign out"], target: .security),
            SettingsEntry(title: "Notifications", icon: .bell, place: "This phone", words: ["alerts"], target: .page(.notifications)),
            SettingsEntry(title: "Appearance", icon: .palette, place: "This phone", words: ["theme", "accent", "background", "monos only"], target: .page(.appearance)),
            SettingsEntry(title: "Stay connected", icon: .location, place: "This phone", words: ["background", "location"], target: .page(.connected)),
            SettingsEntry(title: "Profile", icon: .account, place: "Account", words: ["display name", "handle", "sign out"], target: .page(.profile)),
            SettingsEntry(title: "Invites", icon: .userAdd, place: "Account", target: .page(.invites)),
            SettingsEntry(title: "Accounts and usage", icon: .chart, place: computer, words: ["limit", "model"], target: .page(.usage)),
            SettingsEntry(title: "Cloud", icon: .cloud, place: computer, words: ["sandbox", "codespace"], target: .page(.cloud)),
            SettingsEntry(title: "Devices and access", icon: .phone, place: computer, words: ["revoke"], target: .page(.devices)),
            SettingsEntry(title: "Report a bug", icon: .bug, place: computer, target: .page(.bug)),
        ]
        return all.filter { matches($0.title) || $0.words.contains(where: matches) }
    }
}
