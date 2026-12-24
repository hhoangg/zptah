import SwiftUI

/// S85: the computer's version, and updating it from here.
struct UpdateScreen: View {
    let store: AppStore
    @State private var status: UpdateStatus?
    @State private var failure: String?

    var body: some View {
        let state = store.computerSettings
        Page(title: "zptah update", subtitle: store.computer.name) {
            if let status {
                SettingsCard {
                    ListRow(icon: .computer, title: "Current version", value: status.current, trailing: .none)
                    RowDivider()
                    ListRow(icon: .download, title: "Latest version", value: status.latest, trailing: .none)
                }
                if state.updating {
                    Banner(icon: .download, title: "Updating \(store.computer.name)", subtitle: "It restarts and this phone reconnects on its own.", style: .info).padding(.top, 14)
                } else if let problem = status.problem {
                    Banner(icon: .warning, title: "Update problem", subtitle: problem, style: .warning).padding(.top, 14)
                } else if !status.available {
                    FootNote("\(store.computer.name) is up to date.").padding(.top, 12)
                } else if !store.computer.canControl {
                    FootNote("Updating needs Control of \(store.computer.name).").padding(.top, 12)
                }
            } else if let failure {
                EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not read it", message: failure).padding(.top, 80)
            } else {
                RowGroup(Array(0..<2), id: \.self) { _ in SkeletonRow() }
            }
        } footer: {
            if let status, status.available, store.computer.canControl, !state.updating {
                WideButton(label: "Update and restart", disabled: state.busy) {
                    state.updatingFrom = status.current
                    state.sheet = .update(status.running)
                }
                    .padding(.horizontal, Metric.margin).padding(.bottom, 10)
            }
        }
        .computerSheets(store)
        .task(id: state.revision) { await read() }
        // While it installs, the computer says if it failed; a finished update shows as the new version.
        .task(id: state.updating) {
            while state.updating, !Task.isCancelled {
                try? await Task.sleep(for: .seconds(5))
                await read()
                if let status, status.ends(updateFrom: state.updatingFrom) { state.updating = false }
            }
        }
    }

    private func read() async {
        guard let backend = store.computerSettingsBackend else { return }
        do {
            let read = try await backend.updateStatus()
            guard !Task.isCancelled else { return }
            status = read
            failure = nil
        } catch {
            guard !Task.isCancelled else { return }
            // A computer that restarts cannot answer for a while.
            if status == nil { failure = error.localizedDescription }
        }
    }
}
