import SwiftUI
import UIKit

/// S77 the alerts of this phone, S214 when iOS blocks them, S215 all paused, S216 the test notification.
struct NotificationSettingsScreen: View {
    let store: AppStore

    private var account: AccountState { store.account }
    /// The sample app draws the states of S214, S215 and S216 side by side.
    private var gallery: Bool { store.showsStateGallery }

    var body: some View {
        let settings = account.alerts
        let paused = settings?.paused == true && settings?.permission != .denied
        Page(title: "Notifications") {
            if let settings {
                if settings.permission == .denied {
                    blocked
                } else if gallery, account.testResult != nil {
                    testGallery
                } else {
                    content(settings)
                }
            }
        } footer: {
            if paused {
                Button("Resume all") { change { $0.paused = false } }
                    .buttonStyle(PillButtonStyle(height: 50))
                    .padding(.horizontal, Metric.margin)
                    .padding(.bottom, 4)
            }
        }
        .task { await load() }
        // Back from the iOS Settings app, where notifications are allowed or blocked.
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in Task { await load() } }
        .onDisappear { account.testResult = nil }
    }

    private func load() async { account.alerts = await store.preferencesBackend?.alertSettings() }

    /// Shows the choice at once and keeps what the phone says it kept.
    private func change(_ edit: (inout AlertSettings) -> Void) {
        guard var settings = account.alerts, let backend = store.preferencesBackend else { return }
        edit(&settings)
        account.alerts = settings
        Task { account.alerts = await backend.setAlerts(settings) }
    }

    @ViewBuilder private func content(_ settings: AlertSettings) -> some View {
        VStack(spacing: 0) {
            SwitchRow(icon: .bell, title: "Allow notifications", isOn: Binding(get: { settings.allows }, set: { on in change { $0.on = on } }))
            RowDivider()
            if settings.paused {
                SwitchRow(icon: .pause, title: "Pause all", isOn: Binding(get: { true }, set: { on in change { $0.paused = on } }))
            } else {
                Button { change { $0.paused = true } } label: { ListRow(icon: .pause, title: "Pause all", value: "Off") }
                    .buttonStyle(RowButtonStyle())
                    .disabled(!settings.allows)
            }
        }
        .modifier(Grouped())
        if settings.paused {
            let many = settings.groups.count > 1
            Banner(icon: .pause, title: many ? "Paused for \(settings.groups.count) computers" : "Paused on this phone", subtitle: "Resume brings back the same choices.", style: .info)
                .padding(.top, 10)
        }
        ForEach(gallery && settings.paused ? Array(settings.groups.prefix(1)) : settings.groups) { group in
            SectionLabel(title: group.title).padding(.top, 18)
            self.group(group, settings: settings)
        }
        if gallery, settings.paused {
            SectionLabel(title: "When one computer does not answer").padding(.top, 18)
            Banner(icon: .server, title: "build-box was not changed", subtitle: "The others were. Try again.", style: .warning)
        }
        if !settings.paused {
            VStack(spacing: 0) {
                if let content = settings.messageContent {
                    ListRow(icon: .eye, title: "Message content", subtitle: "Changed on the computer", value: content, trailing: .none)
                    RowDivider()
                }
                if settings.hasWidgets {
                    Button { store.path.append(.upcoming("Widgets and Live Activity")) } label: { ListRow(icon: .bolt, title: "Widgets and Live Activity") }
                        .buttonStyle(RowButtonStyle())
                    RowDivider()
                }
                testRow(subtitle: nil)
            }
            .modifier(Grouped())
            .padding(.top, 18)
            if let result = account.testResult {
                banner(result).padding(.top, 12)
            }
        }
    }

    private func group(_ group: AlertSettings.Group, settings: AlertSettings) -> some View {
        func binding(_ key: WritableKeyPath<AlertSettings.Group, Bool>) -> Binding<Bool> {
            Binding(
                get: { !settings.paused && group[keyPath: key] },
                set: { on in change { if let at = $0.groups.firstIndex(where: { $0.id == group.id }) { $0.groups[at][keyPath: key] = on } } }
            )
        }
        // Paused, the rows are short and say nothing more.
        let tall = group.monos != nil && !settings.paused
        return VStack(spacing: 0) {
            SwitchRow(icon: .alert, title: "Approvals and questions", subtitle: tall ? "When an agent needs your answer" : nil, isOn: binding(\.asks))
            RowDivider()
            SwitchRow(icon: .success, title: "Agent finished", subtitle: tall ? "When an agent completes its work" : nil, isOn: binding(\.finished))
            if let monos = group.monos {
                RowDivider()
                SwitchRow(icon: .chat, title: "Messages from Monos", subtitle: tall ? "When a Mono writes to you" : nil, isOn: Binding(
                    get: { !settings.paused && monos },
                    set: { on in change { if let at = $0.groups.firstIndex(where: { $0.id == group.id }) { $0.groups[at].monos = on } } }
                ))
            }
        }
        .modifier(Grouped())
        .allowsHitTesting(!settings.paused)
        .disabled(!settings.paused && !settings.allows)
    }

    private func testRow(subtitle: String?) -> some View {
        Button {
            guard let backend = store.preferencesBackend else { return }
            Task { account.testResult = await backend.sendTestAlert() }
        } label: {
            ListRow(icon: .play, title: "Send a test notification", subtitle: subtitle, trailing: .none)
        }
        .buttonStyle(RowButtonStyle())
    }

    private func banner(_ result: TestAlertResult) -> some View {
        let look: (IconName, Banner.Style) = switch result {
        case .sent: (.success, .success)
        case .tooMany: (.hourglass, .warning)
        case .off: (.bell, .warning)
        case .unknownPhone: (.phone, .danger)
        case .noAnswer: (.wifiOff, .danger)
        }
        return Banner(icon: look.0, title: result.title, subtitle: result.note, style: look.1)
    }

    @ViewBuilder private var testGallery: some View {
        testRow(subtitle: "A real one, to this phone").modifier(Grouped())
        SectionLabel(title: "What can come back").padding(.top, 18)
        VStack(spacing: 12) {
            ForEach([TestAlertResult.sent, .tooMany, .off, .unknownPhone, .noAnswer], id: \.self) { banner($0) }
        }
    }

    @ViewBuilder private var blocked: some View {
        EmptyState(icon: .bell, iconColor: Tone.warning, title: "Notifications are blocked", message: "Open Settings, choose zptah, then turn on Allow Notifications.", spacing: 10, width: 270)
            .padding(.top, 43)
        Button { store.preferencesBackend?.openSystemSettings() } label: { Label { Text("Open Settings") } icon: { Icon(.settings, size: 18) } }
            .buttonStyle(PillButtonStyle(height: 50))
            .padding(.top, 24)
        if gallery {
            SectionLabel(title: "Other reasons").padding(.top, 22)
            VStack(spacing: 12) {
                Banner(icon: .bell, title: "No permission was given", subtitle: "Turn them on when you want them.", style: .warning)
                Banner(icon: .refresh, title: "This phone was signed off", subtitle: "Turn notifications on again.", style: .warning)
            }
        }
    }
}

/// Rows of different kinds on one surface.
struct Grouped: ViewModifier {
    var fill: Color?
    func body(content: Content) -> some View {
        content
            .background(fill ?? Tone.surface)
            .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
    }
}
