import SwiftUI

/// S229: what new cloud instances get, the Docker accounts, and each project's defaults. Signing in and adding
/// accounts happen on the computer: no token passes through the phone.
struct CloudSettingsScreen: View {
    let store: AppStore
    @State private var settings: CloudSettingsInfo?
    @State private var failure: String?

    var body: some View {
        let state = store.cloud
        Page(title: "Cloud settings", subtitle: store.computer.name) {
            if let settings {
                content(settings)
                if let problem = state.problem ?? (store.showsStateGallery ? "The connection was lost. Try again." : nil) {
                    Banner(icon: .warning, title: "Could not change the settings", subtitle: problem, style: .danger).padding(.top, 14)
                }
            } else if let failure {
                EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not read them", message: failure).padding(.top, 80)
            } else {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            }
        }
        .task(id: state.revision) { await read() }
        .onDisappear { state.problem = nil }
    }

    @ViewBuilder private func content(_ settings: CloudSettingsInfo) -> some View {
        SettingsCard {
            ListRow(icon: .server, title: "GitHub Codespaces", subtitle: settings.github == nil ? "Not signed in on \(store.computer.name)" : "Signed in on \(store.computer.name)", trailing: .none)
            if !settings.scoped {
                RowDivider()
                SwitchRow(icon: .sparkle, title: "Copy my Claude setup", subtitle: "For every new cloud instance", isOn: Binding(get: { settings.copySetup }, set: { on in
                    if on, !settings.noticeAccepted { store.cloud.sheet = .notice(settings.notice) } else { change(.copySetup(on, acknowledge: false)) }
                }))
                RowDivider()
                SwitchRow(icon: .note, title: "Copy my instructions", subtitle: "Your CLAUDE.md and its rules", isOn: Binding(get: { settings.copyInstructions }, set: { change(.copyInstructions($0)) }))
            }
        }
        .disabled(!store.canAnswerNow || store.cloud.busy)
        if !settings.scoped {
            if !settings.accounts.isEmpty {
                SectionLabel(title: "Docker accounts").padding(.top, 18)
                RowGroup(settings.accounts) { account in
                    Button {
                        store.cloudChange { backend in
                            let plan = try await backend.removalPlan(account: account)
                            // Not over a page that was left while the computer answered.
                            if store.path.last == .cloud(.settings) && store.cloud.sheet == nil { store.cloud.sheet = .remove(plan) }
                        }
                    } label: {
                        ListRow(icon: account.works ? .cloud : .cloudOff, title: account.name, subtitle: account.note, value: "Remove", valueColor: Tone.danger,
                                iconColor: account.works ? Tone.text : Tone.warning, trailing: .none)
                    }
                    .buttonStyle(RowButtonStyle())
                    .accessibilityLabel("Remove \(account.name), \(account.note)")
                }
                .disabled(!store.canAnswerNow || store.cloud.busy)
            }
            FootNote("Add an account or sign in to GitHub on the computer. No token is ever sent here.").padding(.top, 10)
        }
        if !settings.projects.isEmpty {
            SectionLabel(title: "Defaults of a project").padding(.top, 14)
            RowGroup(settings.projects) { project in
                Button { store.path.append(.cloud(.projectDefaults(projectId: project.id))) } label: {
                    ListRow(icon: .folder, title: project.name, value: project.backend == "codespace" ? "Codespace" : "Docker sandbox")
                }
                .buttonStyle(RowButtonStyle())
            }
        }
    }

    private func change(_ change: CloudSettingsChange) {
        store.cloudChange { settings = try await $0.change(change) }
    }

    private func read() async {
        guard let backend = store.cloudBackend else { return }
        do {
            let read = try await backend.cloudSettings()
            guard !Task.isCancelled else { return }
            settings = read
            failure = nil
        } catch {
            guard !Task.isCancelled else { return }
            if settings == nil { failure = error.localizedDescription }
        }
    }
}

/// S230: how new cloud sessions of a project start.
struct CloudDefaultsScreen: View {
    let store: AppStore
    let projectId: String
    @State private var settings: CloudSettingsInfo?
    @State private var project: CloudSettingsInfo.Project?
    /// As read: saving sends only what differs from it.
    @State private var read: CloudSettingsInfo.Project?
    @State private var idle = ""
    @State private var failure: String?

    var body: some View {
        Page(title: project?.name ?? "Cloud defaults", subtitle: project == nil ? nil : "Cloud defaults") {
            if let settings, let project {
                SectionLabel(title: "New cloud sessions start in")
                Segmented(options: [("codespace", "Codespace"), ("sandbox", "Docker sandbox")], selected: project.backend) { self.project?.backend = $0 }
                field("Machine type", text: Binding(get: { project.machine }, set: { self.project?.machine = $0 }), hint: "Empty uses the default machine.")
                    .padding(.top, 16)
                field("Stop when idle (minutes)", text: $idle, hint: nil, error: minutes(settings) == nil ? "Use a number from \(settings.idleRange.lowerBound) to \(settings.idleRange.upperBound)." : nil)
                    .keyboardType(.numberPad).padding(.top, 14)
                field("Base branch", text: Binding(get: { project.branch }, set: { self.project?.branch = $0 }), hint: "Empty uses the branch of the project folder.")
                    .padding(.top, 14)
                if !settings.scoped {
                    SectionLabel(title: "With Docker sandbox").padding(.top, 14)
                    Menu {
                        Button("None") { self.project?.account = nil }
                        ForEach(settings.accounts) { account in Button(account.name) { self.project?.account = account.id } }
                    } label: {
                        ListRow(icon: .account, title: "Docker account", value: settings.accounts.first { $0.id == project.account }?.name ?? "None")
                    }
                    .buttonStyle(RowButtonStyle())
                    .modifier(Grouped())
                    .disabled(!project.sandboxConfigured)
                    .opacity(project.sandboxConfigured ? 1 : 0.4)
                    if !project.sandboxConfigured {
                        FootNote("Set up Docker sandbox for this project on \(store.computer.name) before picking an account.").padding(.top, 8)
                    }
                }
                FootNote("Applies from the next start. Running sessions keep theirs.").padding(.top, 10)
                if let problem = store.cloud.problem { Banner(icon: .warning, title: "Not saved", subtitle: problem, style: .danger).padding(.top, 14) }
            } else if let failure {
                EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not read them", message: failure).padding(.top, 80)
            } else {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            }
        } footer: {
            if let settings, var project {
                WideButton(label: "Save", disabled: minutes(settings) == nil || store.cloud.busy || !store.canAnswerNow) {
                    project.idleMinutes = minutes(settings) ?? project.idleMinutes
                    let old = read ?? project
                    store.cloudChange { backend in
                        if project != old { _ = try await backend.change(.project(project, from: old)) }
                        store.succeeded = "Saved"
                        store.toast = "Saved"
                        if store.path.last == .cloud(.projectDefaults(projectId: projectId)) { store.path.removeLast() }
                    }
                }
                .padding(.horizontal, Metric.margin).padding(.bottom, 10)
            }
        }
        .task { await read() }
        .onDisappear { store.cloud.problem = nil }
    }

    private func minutes(_ settings: CloudSettingsInfo) -> Int? {
        Int(idle).flatMap { settings.idleRange.contains($0) ? $0 : nil }
    }

    private func field(_ label: String, text: Binding<String>, hint: String?, error: String? = nil) -> some View {
        LabeledField(placeholder: "", label: label, text: text, hint: hint, error: error, verbatim: true)
    }

    private func read() async {
        guard project == nil, let backend = store.cloudBackend else { return }
        do {
            let read = try await backend.cloudSettings()
            guard let found = read.projects.first(where: { $0.id == projectId }) else { failure = "That project is not there any more."; return }
            settings = read
            project = found
            self.read = found
            idle = store.showsStateGallery ? "300" : "\(found.idleMinutes)"
        } catch {
            failure = error.localizedDescription
        }
    }
}
