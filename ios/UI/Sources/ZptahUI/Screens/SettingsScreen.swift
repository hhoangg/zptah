import SwiftUI

/// S06 Settings. A row without a known value shows none.
struct SettingsScreen: View {
    let store: AppStore
    let topRequest: Int

    private struct Entry: Identifiable {
        let page: SettingsPage
        var value: String?
        var color = Tone.muted
        var id: String { page.id }
    }

    var body: some View {
        TabScreen(store: store, title: "Settings", showsHeader: false, topRequest: topRequest) {
            RowGroup([0, 1], id: \.self) { index in
                if index == 0 {
                    row("Computer settings") { ComputerRow(computer: store.computer) }
                } else {
                    Button {
                        if store.computersBackend != nil { store.path.append(.computers(.list)) } else { store.backend?.switchComputer() }
                    } label: { ListRow(icon: .computer, title: "All computers", value: store.settings.computers.map(String.init)) }.buttonStyle(RowButtonStyle())
                }
            }
            .padding(.top, 14)
            section(store.computer.name, computerEntries)
            if store.selectionBackend?.listsInSettings == true {
                Button { store.path.append(.pairing(.selection)) } label: { ListRow(icon: .folder, title: "On this phone") }
                    .buttonStyle(RowButtonStyle())
                    .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                    .padding(.top, 10)
            }
            section("This phone and account", accountEntries)
        }
    }

    @ViewBuilder private func section(_ title: String, _ entries: [Entry]) -> some View {
        SectionLabel(title: title).padding(.top, 10)
        RowGroup(entries) { entry in
            Button { store.open(entry.page) } label: { ListRow(icon: entry.page.icon, title: entry.page.title, value: entry.value, valueColor: entry.color) }
                .buttonStyle(RowButtonStyle())
        }
    }

    private func row<Label: View>(_ page: String, @ViewBuilder label: () -> Label) -> some View {
        Button { store.path.append(store.settingsRoute(page)) } label: { label() }.buttonStyle(RowButtonStyle())
    }

    private var computerEntries: [Entry] {
        let values = store.settings
        let toConfirm = values.devicesToConfirm.flatMap { $0 > 0 ? "\($0) to confirm" : nil }
        return [
            Entry(page: .notifications, value: values.notificationsOn.map(Self.onOff)),
            Entry(page: .usage, value: values.usagePercent.map { "\($0)% used" }),
            Entry(page: .vault, value: values.vaultEntries.map { $0 == 1 ? "1 entry" : "\($0) entries" }),
            Entry(page: .cloud, value: values.cloudRunning.flatMap { $0 > 0 ? "\($0) running" : nil }),
            Entry(page: .devices, value: toConfirm, color: Tone.warning),
        ]
    }

    private var accountEntries: [Entry] {
        [
            Entry(page: .appearance, value: Look.shared.summary),
            Entry(page: .profile),
            Entry(page: .connected, value: store.settings.staysConnected.map(Self.onOff)),
            Entry(page: .invites, value: store.settings.invitesLeft.map { "\($0) left" }),
            Entry(page: .bug),
        ]
    }

    private static func onOff(_ on: Bool) -> String { on ? "On" : "Off" }
}
