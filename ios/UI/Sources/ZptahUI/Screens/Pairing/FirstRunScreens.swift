import SwiftUI

/// S16: which alerts to post. A choice the app cannot honour is left out (`nil`).
public struct NotificationsStepScreen: View {
    @Binding var asks: Bool
    @Binding var finished: Bool
    var monos: Binding<Bool>?
    let turnOn: () -> Void
    let skip: () -> Void

    public init(asks: Binding<Bool>, finished: Binding<Bool>, monos: Binding<Bool>?, turnOn: @escaping () -> Void, skip: @escaping () -> Void) {
        _asks = asks
        _finished = finished
        self.monos = monos
        self.turnOn = turnOn
        self.skip = skip
    }

    public var body: some View {
        AuthPage(lift: -4) {
            VStack(spacing: 12) {
                example(.alert, Tone.warning, "Pixel needs your approval", "Run a command in storefront", icon: .terminal)
                example(.success, Tone.success, "Fix flaky login test", "Finished. 41 tests pass.")
                if monos != nil { example(.chat, Tone.accent, "Relay", "The build is green on main.") }
            }
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, minHeight: 250)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.sheetRadius, style: .continuous))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Examples of alerts")
            .padding(.top, 49)
            Text("Know when you are needed").type(.title).padding(.top, 28).accessibilityAddTraits(.isHeader)
            Text(monos == nil
                 ? "zptah tells you when an agent asks for approval or finishes. You choose which ones."
                 : "zptah tells you when an agent asks for approval, finishes, or when a Mono writes to you. You choose which ones.")
                .type(.body, Tone.muted).padding(.top, 10)
            VStack(spacing: 0) {
                SwitchRow(icon: .alert, title: "Approvals and questions", isOn: $asks)
                RowDivider()
                SwitchRow(icon: .success, title: "Agent finished", isOn: $finished)
                if let monos {
                    RowDivider()
                    SwitchRow(icon: .chat, title: "Messages from Monos", isOn: monos)
                }
            }
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .padding(.top, 18)
        } buttons: {
            WideButton(label: "Turn on notifications", action: turnOn)
            WideButton(label: "Not now", variant: .ghost, action: skip)
        }
    }

    private func example(_ mark: IconName, _ color: Color, _ title: String, _ text: String, icon: IconName? = nil) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Icon(icon ?? mark, size: 20).foregroundStyle(color)
                .frame(width: 36, height: 36)
                .background(Tone.background, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            VStack(alignment: .leading, spacing: 1) {
                Text(title).type(.label).lineLimit(1)
                Text(text).type(.meta, Tone.muted).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, -1)
            Text("now").type(.caption, Tone.muted)
        }
        .padding(12)
        .frame(height: 60)
        .background(Tone.raised, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
    }
}

/// S17: keeping the link open in the background with the location permission.
public struct StayConnectedScreen: View {
    let allow: () -> Void
    let skip: () -> Void

    public init(allow: @escaping () -> Void, skip: @escaping () -> Void) {
        self.allow = allow
        self.skip = skip
    }

    public var body: some View {
        AuthPage(lift: -4) {
            ZStack {
                Circle().fill(Tone.accentFill).frame(width: 150, height: 150)
                Circle().fill(Tone.accentFill).frame(width: 100, height: 100)
                Icon(.location, size: 40).foregroundStyle(Tone.accent)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 190)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.sheetRadius, style: .continuous))
            .accessibilityHidden(true)
            .padding(.top, 53)
            Text("Stay connected").type(.title).padding(.top, 28).accessibilityAddTraits(.isHeader)
            Text("Optional. iOS pauses apps you are not using. Location access keeps the link to your computer open so alerts arrive on time.")
                .type(.body, Tone.muted).padding(.top, 10)
            RowGroup([0, 1, 2], id: \.self) { row in
                switch row {
                case 0: ListRow(icon: .keyhole, title: "Your location is never read", subtitle: "Not stored and not sent anywhere", trailing: .none)
                case 1: ListRow(icon: .bolt, title: "Uses noticeable battery", subtitle: "About as much as a navigation app", trailing: .none)
                default: ListRow(icon: .info, title: "Shows the location indicator", subtitle: "Turn it off any time in Settings", trailing: .none)
                }
            }
            .padding(.top, 18)
        } buttons: {
            WideButton(label: "Allow location", action: allow)
            WideButton(label: "Skip for now", variant: .ghost, action: skip)
        }
    }
}

/// S23: the computer has to confirm this phone.
public struct WaitingScreen: View {
    let computer: String
    /// Of this phone's key, lowercase hex.
    let fingerprint: String
    let back: () -> Void
    let actionLabel: String
    let action: () -> Void

    public init(computer: String, fingerprint: String, back: @escaping () -> Void, actionLabel: String, action: @escaping () -> Void) {
        self.computer = computer
        self.fingerprint = fingerprint
        self.back = back
        self.actionLabel = actionLabel
        self.action = action
    }

    public var body: some View {
        AuthPage(title: computer, subtitle: "Waiting for confirmation", back: back, lift: 6) {
            VStack(spacing: 0) {
                Icon(.phone, size: 40).foregroundStyle(Tone.accent)
                    .frame(width: 96, height: 96)
                    .background(Tone.accentFill, in: Circle())
                    .accessibilityHidden(true)
                Text("Confirm this device").type(.title).padding(.top, 30).accessibilityAddTraits(.isHeader)
                Text("On \(computer), choose Confirm on the device\nwhose fingerprint matches this one.").type(.body, Tone.muted).padding(.top, 4)
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.top, 63)
            FingerprintWell(label: "This device", hex: fingerprint).padding(.top, 22)
            ConnectSteps(steps: [
                .init(state: .done, title: "Signed in"),
                .init(state: .running, title: "Waiting for \(computer)", note: "New devices start as read only"),
                .init(state: .pending, title: "Load your workspace"),
            ])
            .padding(.top, 16)
        } buttons: {
            WideButton(label: actionLabel, variant: .secondary, action: action)
        }
    }
}

/// S24: which projects and Monos this phone sees. The computer checks every change.
public struct SelectionScreen: View {
    let computer: String
    let canWiden: Bool
    @State private var selection: PhoneSelection
    let original: PhoneSelection
    var problem: String?
    let back: () -> Void
    let save: (PhoneSelection) -> Void

    public init(computer: String, canWiden: Bool, selection: PhoneSelection, problem: String? = nil,
                back: @escaping () -> Void, save: @escaping (PhoneSelection) -> Void) {
        self.computer = computer
        self.canWiden = canWiden
        _selection = State(initialValue: selection)
        original = selection
        self.problem = problem
        self.back = back
        self.save = save
    }

    public var body: some View {
        AuthPage(title: "On this phone", subtitle: computer, back: back, lift: 6) {
            Text("Pick the projects and Monos this phone can see. You can change this later in Settings.").type(.body, Tone.muted)
            if let problem { Banner(icon: .warning, title: "Not saved", subtitle: problem, style: .danger).padding(.top, 14) }
            if !selection.projects.isEmpty {
                SectionLabel(title: "Projects", link: canWiden && selection.projects.contains { !$0.picked } ? "Select all" : nil) {
                    for at in selection.projects.indices { selection.projects[at].picked = true }
                }
                .padding(.top, 16)
                rows(\.projects, icon: .folder)
            }
            if !selection.monos.isEmpty {
                SectionLabel(title: "Monos").padding(.top, 18)
                rows(\.monos, icon: .bot)
            }
            SwitchRow(icon: .layers, title: "Share new projects too",
                      subtitle: canWiden ? "Adding later asks for your passkey" : "Turning it on needs your passkey",
                      isOn: $selection.shareNewProjects)
                .disabled(!canWiden && original.grantedProjects != nil)
                .padding(.top, 18)
            if !canWiden, (selection.projects + selection.monos).contains(where: { !$0.shared }) {
                FootNote("This phone can only take away here. Add more in the web app, with your passkey.").padding(.top, 8)
            }
        } buttons: {
            WideButton(label: canWiden ? "Confirm and save" : "Save", disabled: !canWiden && selection == original) { save(selection) }
            WideButton(label: canWiden ? "Choose later" : "Cancel", variant: .secondary, action: back)
        }
    }

    private func rows(_ path: WritableKeyPath<PhoneSelection, [PhoneSelection.Item]>, icon: IconName) -> some View {
        RowGroup(selection[keyPath: path]) { item in
            Button {
                if let at = selection[keyPath: path].firstIndex(where: { $0.id == item.id }) {
                    selection[keyPath: path][at].picked.toggle()
                    if path == \PhoneSelection.projects, !selection[keyPath: path][at].picked { selection.shareNewProjects = false }
                }
            } label: {
                ListRow(icon: icon, title: item.name, subtitle: item.shared ? item.note : "Not shared", trailing: .check(item.picked))
            }
            .buttonStyle(RowButtonStyle())
            .disabled(!canWiden && !item.shared)
        }
    }
}
