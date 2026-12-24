import SwiftUI

/// S217: what a new chat starts with. Kept on this phone; the new-session page still shows it before anything starts.
struct DefaultModelScreen: View {
    let store: AppStore
    @State private var catalog: ModelCatalog?
    @State private var failure: String?
    @State private var choice = SessionDefault()

    private var computer: String { store.computerSettingsBackend?.computerKey ?? "" }

    var body: some View {
        Page(title: "Default model", subtitle: store.computer.name) {
            if let catalog {
                let chosen = catalog.models.first { $0.id == choice.model && $0.harness == choice.harness }
                SectionLabel(title: "New chats start with")
                SettingsCard {
                    SettingsAction(icon: .computer, title: "Computer default", subtitle: "Whatever \(store.computer.name) uses", trailing: .check(chosen == nil)) {
                        choice.model = nil; choice.modelName = nil; choice.harness = nil; choice.effort = nil
                        save()
                    }
                    ForEach(catalog.models) { model in
                        RowDivider()
                        SettingsAction(icon: .sparkle, title: model.name, subtitle: model.note ?? model.provider, trailing: .check(chosen?.id == model.id && chosen?.harness == model.harness)) {
                            choice.model = model.id; choice.modelName = model.name; choice.harness = model.harness; choice.effort = model.defaultEffort
                            save()
                        }
                    }
                }
                if let chosen, !chosen.efforts.isEmpty {
                    SectionLabel(title: "Effort").padding(.top, 18)
                    Segmented(options: chosen.efforts.map { ($0.id, $0.label) }, selected: choice.effort ?? chosen.defaultEffort ?? "") {
                        choice.effort = $0
                        save()
                    }
                }
                let access = catalog.accessModes.filter { $0.id != "full-access" }
                if !access.isEmpty {
                    SectionLabel(title: "Access").padding(.top, 18)
                    RowGroup(access) { mode in
                        SettingsAction(icon: icon(mode.id), title: mode.label, subtitle: mode.hint.isEmpty ? nil : mode.hint,
                                  trailing: .check(mode.id == (choice.access ?? catalog.access))) {
                            choice.access = mode.id
                            save()
                        }
                    }
                }
                FootNote("Full access can only be set on the computer. Saved on this phone.").padding(.top, 10)
            } else if let failure {
                EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not read it", message: failure).padding(.top, 80)
            } else {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            }
        }
        .task { await load() }
    }

    private func icon(_ mode: String) -> IconName {
        switch mode {
        case "supervised": .shield
        case "auto": .zap
        default: .edit
        }
    }

    private func save() { SessionDefault.write(choice, for: computer) }

    private func load() async {
        choice = SessionDefault.read(computer)
        guard let backend = store.sessionsBackend else { return }
        guard let project = store.projectList.first else { failure = "Add a project on \(store.computer.name) first."; return }
        do {
            guard let read = try await backend.newSessionOptions(projectId: project.id).catalog else { failure = "\(store.computer.name) sent no models."; return }
            catalog = read
        } catch {
            failure = error.localizedDescription
        }
    }
}
