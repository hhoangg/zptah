import SwiftUI

extension TerminalRefusal {
    func banner(_ computer: String) -> Banner {
        switch self {
        case .passkeyCancelled: Banner(icon: .fingerprint, title: "Passkey was cancelled", subtitle: "No terminal was opened.", style: .warning)
        case .tooMany: Banner(icon: .terminal, title: "Too many terminals are open", subtitle: "Close one and try again.", style: .warning)
        case .readOnly: Banner(icon: .lock, title: "This phone can only read", subtitle: "A terminal needs Control.", style: .warning)
        case .off: Banner(icon: .lock, title: "Terminals are off for this phone", subtitle: "Allow them on \(computer).", style: .warning)
        case .folder: Banner(icon: .folder, title: "That folder is not allowed", subtitle: "Use a folder inside the project.", style: .danger)
        case .noAnswer: Banner(icon: .computerOff, title: "\(computer) did not answer", subtitle: "Try again.", style: .danger)
        }
    }
}

/// S71: what opening a terminal means, before the passkey check.
struct TerminalOpenScreen: View {
    let store: AppStore
    @State var project: String
    @State private var folder = "Project root"

    var body: some View {
        let state = store.terminal
        Page(title: "Terminal", subtitle: store.computer.name) {
            VStack(spacing: 0) {
                Icon(.terminal, size: 36).frame(width: 80, height: 80).background(Tone.surface, in: Circle()).padding(.top, 8)
                Text("Open a terminal").type(.title).padding(.top, 20).accessibilityAddTraits(.isHeader)
                Text("This opens a real shell on your computer, as the user who runs zptah. Every open asks for your passkey first.")
                    .type(.body, Tone.soft).padding(.top, 14)
            }
            .frame(maxWidth: .infinity)
            if let refusal = state.refusal { refusal.banner(store.computer.name).padding(.top, 16) }
            SettingsCard {
                menu("Project", value: project, options: store.projectList.map(\.name)) { project = $0; folder = "Project root" }
                RowDivider()
                menu("Folder", value: folder, options: store.terminalBackend?.terminalFolders(project: project) ?? []) { folder = $0 }
            }
            .padding(.top, 18)
            SettingsCard {
                ListRow(icon: .clock, title: "Closes after 15 min idle", subtitle: "8 hours at most", trailing: .none)
                RowDivider()
                ListRow(icon: .success, title: "Allowed for this phone", subtitle: "Turn it off any time on \(store.computer.name)", iconColor: Tone.success, trailing: .none)
            }
            .padding(.top, 18)
        } footer: {
            WideButton(label: "Open terminal", icon: .fingerprint, disabled: state.busy || !store.canTypeInTerminal) { open() }
                .padding(.horizontal, Metric.margin)
        }
        .onAppear { if !store.canTypeInTerminal { state.refusal = .readOnly } }
        .onDisappear { state.refusal = nil }
    }

    private func menu(_ title: String, value: String, options: [String], pick: @escaping (String) -> Void) -> some View {
        Menu {
            ForEach(options, id: \.self) { option in Button(option) { pick(option) } }
        } label: {
            ListRow(icon: .folder, title: title, value: value)
        }
        .buttonStyle(RowButtonStyle())
    }

    /// One tap is one passkey check and one terminal.
    private func open() {
        let state = store.terminal
        guard !state.busy, let backend = store.terminalBackend else { return }
        state.busy = true
        state.refusal = nil
        Task {
            defer { state.busy = false }
            do {
                let id = try await backend.openTerminal(project: project, folder: folder)
                if case .terminal(.open)? = store.path.last { store.path.removeLast() }
                store.path.append(.terminal(.screen(id: id)))
            } catch {
                state.refusal = error as? TerminalRefusal ?? .noAnswer
            }
        }
    }
}

struct TerminalRefusalsScreen: View {
    let store: AppStore

    var body: some View {
        Page(title: "Terminal", subtitle: store.computer.name) {
            SectionLabel(title: "After Open terminal")
            VStack(spacing: 12) {
                ForEach(TerminalRefusal.allCases, id: \.self) { $0.banner(store.computer.name) }
            }
        } footer: {
            WideButton(label: "Try again", icon: .refresh) { store.path.removeLast() }.padding(.horizontal, Metric.margin).padding(.bottom, 10)
        }
    }
}
