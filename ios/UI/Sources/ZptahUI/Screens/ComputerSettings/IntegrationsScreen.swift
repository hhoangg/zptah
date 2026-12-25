import SwiftUI

/// S87: Slack, Dot and trusted sites, to look at. The computer changes them.
struct IntegrationsScreen: View {
    let store: AppStore
    @State private var found: Integrations?
    @State private var read = false

    var body: some View {
        Page(title: "Integrations", subtitle: "\(store.computer.name) · view only") {
            if let found {
                SectionLabel(title: "Slack")
                RowGroup(found.slack) { row in
                    ListRow(icon: row.title == "Dot" ? .bot : .slack, title: row.title, subtitle: row.note, pill: (row.value, row.waiting ? .warning : .success), trailing: .none)
                }
                if !found.threads.isEmpty {
                    SectionLabel(title: "Active threads").padding(.top, 18)
                    RowGroup(found.threads) { ListRow(icon: .chat, title: $0.title, subtitle: $0.note, value: $0.value, trailing: .none) }
                }
                if !found.sites.isEmpty {
                    SectionLabel(title: "Trusted sites, fully automatic").padding(.top, 18)
                    RowGroup(found.sites) { ListRow(icon: .globe, title: $0.title, subtitle: $0.note, value: $0.value, trailing: .none) }
                }
                FootNote("Payments still ask on trusted sites. Tokens, channels and trusted sites are changed on the computer.").padding(.top, 14)
            } else if read {
                EmptyState(icon: .computer, title: "Not on the phone yet", message: "See Slack, Dot and trusted sites on \(store.computer.name).").padding(.top, 80)
            }
        }
        .task {
            found = (try? await store.computerSettingsBackend?.integrations()) ?? nil
            read = true
        }
    }
}
