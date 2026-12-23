import SwiftUI

/// S06 Settings. A row without a known value shows none.
struct SettingsScreen: View {
    let store: AppStore
    let topRequest: Int

    private struct Entry: Identifiable {
        let icon: IconName
        let title: String
        var value: String?
        var color = Tone.muted
        var id: String { title }
    }

    var body: some View {
        TabScreen(store: store, title: "Settings", showsHeader: false, topRequest: topRequest) {
            RowGroup([0, 1], id: \.self) { index in
                if index == 0 {
                    row("Computer settings") { ComputerRow(computer: store.computer) }
                } else {
                    Button { store.backend?.switchComputer() } label: { ListRow(icon: .computer, title: "All computers", value: store.settings.computers.map(String.init)) }.buttonStyle(RowButtonStyle())
                }
            }
            .padding(.top, 14)
            section(store.computer.name, computerEntries)
            section("This phone and account", accountEntries)
        }
    }

    @ViewBuilder private func section(_ title: String, _ entries: [Entry]) -> some View {
        SectionLabel(title: title).padding(.top, 10)
        RowGroup(entries) { entry in
            row(entry.title) { ListRow(icon: entry.icon, title: entry.title, value: entry.value, valueColor: entry.color) }
        }
    }

    private func row<Label: View>(_ page: String, @ViewBuilder label: () -> Label) -> some View {
        Button { store.path.append(.upcoming(page)) } label: { label() }.buttonStyle(RowButtonStyle())
    }

    private var computerEntries: [Entry] {
        let values = store.settings
        let toConfirm = values.devicesToConfirm.flatMap { $0 > 0 ? "\($0) to confirm" : nil }
        return [
            Entry(icon: .bell, title: "Notifications", value: values.notificationsOn.map(Self.onOff)),
            Entry(icon: .chart, title: "Accounts and usage", value: values.usagePercent.map { "\($0)% used" }),
            Entry(icon: .key, title: "Vault", value: values.vaultEntries.map { $0 == 1 ? "1 entry" : "\($0) entries" }),
            Entry(icon: .cloud, title: "Cloud", value: values.cloudRunning.flatMap { $0 > 0 ? "\($0) running" : nil }),
            Entry(icon: .phone, title: "Devices and access", value: toConfirm, color: Tone.warning),
        ]
    }

    private var accountEntries: [Entry] {
        [
            Entry(icon: .palette, title: "Appearance", value: "Classic, dark"),
            Entry(icon: .account, title: "Profile and security"),
            Entry(icon: .location, title: "Stay connected", value: store.settings.staysConnected.map(Self.onOff)),
            Entry(icon: .link, title: "Invites", value: store.settings.invitesLeft.map { "\($0) left" }),
            Entry(icon: .bug, title: "Report a bug"),
        ]
    }

    private static func onOff(_ on: Bool) -> String { on ? "On" : "Off" }
}
