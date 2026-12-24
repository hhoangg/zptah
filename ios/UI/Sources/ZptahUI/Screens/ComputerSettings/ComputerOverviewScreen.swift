import SwiftUI

/// S78 Computer settings.
struct ComputerOverviewScreen: View {
    let store: AppStore
    @State private var summary = ComputerSummary()

    var body: some View {
        let computer = store.computer
        let state = store.computerSettings
        let os = summary.os.map { " · \($0)" } ?? ""
        Page(title: computer.name, subtitle: computer.status.label + os) {
            SettingsCard {
                SettingsAction(icon: .edit, title: "Name and look", value: computer.name) {
                    if let id = summary.computerId { store.path.append(.computers(.edit(computer: id))) }
                }
                .disabled(summary.computerId == nil || store.computersBackend == nil)
                if let fingerprint = summary.fingerprint {
                    RowDivider()
                    ListRow(icon: .fingerprint, title: "Fingerprint", value: fingerprint, trailing: .none)
                }
                if store.computersBackend != nil {
                    RowDivider()
                    SettingsAction(icon: .cpu, title: "Computer health", value: summary.healthNote, valueColor: Tone.warning) { store.path.append(.computers(.health)) }
                }
            }
            SettingsCard {
                SettingsAction(icon: .download, title: "zptah update", pill: summary.updateVersion.map { (short($0) + " ready", .info) }) { push(.update) }
                RowDivider()
                SettingsAction(icon: .sparkle, title: "Default model", value: defaultModel) { push(.defaultModel) }
                if store.selectionBackend != nil {
                    RowDivider()
                    SettingsAction(icon: .folder, title: "Projects on this phone", value: summary.projectsShared) { store.path.append(.pairing(.selection)) }
                }
                RowDivider()
                SettingsAction(icon: .phone, title: "Devices and access", value: summary.devicesToConfirm.flatMap { $0 > 0 ? "\($0) to confirm" : nil }, valueColor: Tone.warning) { push(.devices) }
                if let count = summary.allowedActions {
                    RowDivider()
                    SettingsAction(icon: .shieldCheck, title: "Allowed actions", value: "\(count)") { store.path.append(.approvals(.allowed(.computer))) }
                }
                if let linked = summary.linkedComputers, store.computersBackend != nil {
                    RowDivider()
                    SettingsAction(icon: .link, title: "Linked computers", value: "\(linked)") { store.path.append(.computers(.list)) }
                }
            }
            .padding(.top, 18)
            if store.terminalBackend?.listsTerminals == true {
                SettingsCard {
                    SettingsAction(icon: .terminal, title: "Terminal") { store.path.append(.terminal(.list)) }
                }
                .padding(.top, 18)
            }
            SettingsCard {
                SettingsAction(icon: .refresh, title: "Reconnect", trailing: .none) {
                    store.computerSettingsBackend?.reconnect()
                    store.toast = "Reconnecting to \(computer.name)"
                }
            }
            .padding(.top, 18)
            SettingsCard {
                SettingsAction(icon: .close, title: "Forget on this phone", color: Tone.danger, trailing: .none) { state.sheet = .forget }
                if store.computerSettingsBackend?.canUsePasskeyForDevices == true {
                    RowDivider()
                    SettingsAction(icon: .trash, title: "Revoke from account", color: Tone.danger, trailing: .none) { state.sheet = .forget }
                }
            }
            .padding(.top, 18)
        }
        .computerSheets(store)
        .task(id: store.computerSettings.revision) {
            guard let read = await store.computerSettingsBackend?.computerSummary(), !Task.isCancelled else { return }
            summary = read
        }
    }

    private var defaultModel: String {
        let key = store.computerSettingsBackend?.computerKey ?? ""
        return SessionDefault.read(key).modelName ?? "Computer default"
    }

    /// "0.58.0" reads as "0.58".
    private func short(_ version: String) -> String { version.hasSuffix(".0") ? String(version.dropLast(2)) : version }

    private func push(_ route: ComputerSettingsRoute) { store.path.append(.computerSettings(route)) }
}
