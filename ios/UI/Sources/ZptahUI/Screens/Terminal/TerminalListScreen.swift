import SwiftUI

/// S204: the open terminals. Leaving keeps them running; closing one asks first (S205).
struct TerminalListScreen: View {
    let store: AppStore

    var body: some View {
        let state = store.terminal
        Page(title: "Terminals", subtitle: store.computer.name, action: (.add, "New terminal", { new() })) {
            if state.terminals.isEmpty {
                EmptyState(icon: .terminal, title: "No terminals", message: "Open one with the button above.").padding(.top, 80)
            } else {
                RowGroup(state.terminals) { terminal in
                    Button { store.path.append(.terminal(.screen(id: terminal.id))) } label: {
                        ListRow(icon: .terminal, title: terminal.project, subtitle: terminal.note, pill: pill(terminal.status))
                    }
                    .buttonStyle(RowButtonStyle())
                    .contextMenu { Button("Close terminal", role: .destructive) { state.closing = terminal.id } }
                }
                FootNote("A phone can have 2 terminals open, a computer 4. Leaving this page keeps them running.").padding(.top, 18)
            }
            if store.showsStateGallery {
                SectionLabel(title: "Hold the terminal screen").padding(.top, 18)
                SettingsCard {
                    ListRow(icon: .copy, title: "Copy", trailing: .none)
                    RowDivider()
                    ListRow(icon: .clipboard, title: "Paste", trailing: .none)
                }
                SectionLabel(title: "When keys get lost").padding(.top, 18)
                TerminalScreen.lostKeys
            }
        }
        .terminalCloseSheet(store)
    }

    private func new() {
        store.path.append(.terminal(.open(project: store.projectList.first?.name ?? "")))
    }

    private func pill(_ status: TerminalInfo.Status) -> (text: String, style: StatusPill.Style) {
        switch status {
        case .connected: ("Connected", .success)
        case .reconnecting: ("Reconnecting", .warning)
        case .ended: ("Ended", .neutral)
        }
    }
}

extension View {
    func terminalCloseSheet(_ store: AppStore) -> some View {
        bottomSheet(isPresented: Binding(get: { store.terminal.closing != nil }, set: { if !$0 { store.terminal.closing = nil } }), height: 421) {
            ConfirmSheet(icon: .terminal, color: Tone.danger, fill: Tone.dangerFill, title: "Close this terminal?",
                         message: "This ends the shell on \(store.computer.name) and everything running in it.") {
                EmptyView()
            } buttons: {
                WideButton(label: "Close terminal", variant: .destructive, disabled: store.terminal.busy) { close(store) }
                WideButton(label: "Keep it open", variant: .secondary) { store.terminal.closing = nil }
            }
        }
    }

    @MainActor private func close(_ store: AppStore) {
        let state = store.terminal
        guard !state.busy, let id = state.closing, let backend = store.terminalBackend else { return }
        state.busy = true
        Task {
            defer { state.busy = false; state.closing = nil }
            do {
                try await backend.closeTerminal(id)
                state.remove(id)
                if store.path.last == .terminal(.screen(id: id)) { store.path.removeLast() }
            } catch {
                store.toast = error.localizedDescription
            }
        }
    }
}
