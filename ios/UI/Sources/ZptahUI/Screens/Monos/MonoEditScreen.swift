import SwiftUI

/// S49: the settings of a Mono. Every change is saved as it is made.
struct MonoEditScreen: View {
    let store: AppStore
    let mono: String
    @State private var details: MonoDetails?
    @State private var reload = 0
    @State private var sheet: Picker?
    /// Holds the model, account and access of the Mono's chat.
    @State private var box: ChatStore

    enum Picker: String, Identifiable { case name, model, projects; var id: String { rawValue } }

    init(store: AppStore, mono: String) {
        self.store = store
        self.mono = mono
        _box = State(initialValue: ChatStore(ChatRef(.mono, id: mono, title: store.mono(mono)?.name ?? "Mono")))
    }

    var body: some View {
        let summary = store.mono(mono)
        Page(title: "Edit Mono", subtitle: "Saves as you change it") {
            if let summary {
                Loading(store: store, key: reload, load: { try await $0.details(of: mono) }, value: $details) { details in
                    content(summary, details)
                }
            } else {
                MonoBanner(kind: .unavailable)
            }
        }
        .disabled(!store.canAnswerNow)
        .task {
            guard let composer = store.composer else { return }
            try? await composer.loadCatalog(box)
        }
        .bottomSheet(item: $sheet, height: { $0 == .model ? 772 : 560 }) { picker in
            switch picker {
            case .name: if let summary { MonoNameSheet(store: store, mono: summary) { sheet = nil } }
            case .model: ModelSheet(store: store, chat: box) { sheet = nil }
            case .projects: projectsSheet
            }
        }
    }

    private func content(_ summary: MonoSummary, _ details: MonoDetails) -> some View {
        let catalog = box.catalog
        let account = catalog?.usableAccounts.first { $0.id == catalog?.account }
        return VStack(alignment: .leading, spacing: 0) {
            Card {
                button("Name", .edit, summary.name) { sheet = .name }
                if let catalog {
                    RowDivider()
                    button("Model", .sparkle, catalog.modelLabel) { sheet = .model }
                    if let account {
                        RowDivider()
                        button("Account", .account, account.label) { sheet = .model }
                    }
                    RowDivider()
                    access(summary, catalog)
                    RowDivider()
                    subsessions(summary, details, catalog)
                }
            }
            if details.heartbeatMinutes != nil || details.acceptsPeerMessages != nil {
                SectionLabel(title: "On its own").padding(.top, 18)
                Card {
                    if let minutes = details.heartbeatMinutes {
                        Menu {
                            ForEach([0] + details.heartbeatIntervals, id: \.self) { value in
                                Button(Self.interval(value)) { save(.heartbeat(value)) { $0.heartbeatMinutes = value } }
                            }
                        } label: {
                            ListRow(icon: .heart, title: "Heartbeat", subtitle: "Looks for work when nobody writes", value: Self.interval(minutes))
                        }
                    }
                    if details.heartbeatMinutes != nil, details.acceptsPeerMessages != nil { RowDivider() }
                    if let accepts = details.acceptsPeerMessages {
                        SwitchRow(icon: .people, title: "Messages from other Monos", subtitle: "Your instructions come first",
                                  isOn: Binding(get: { accepts }, set: { on in save(.acceptsPeerMessages(on)) { $0.acceptsPeerMessages = on } }))
                    }
                }
            }
            if !details.hardRules.isEmpty {
                SectionLabel(title: details.hardRules.count == 1 ? "Hard rule" : "Hard rules").padding(.top, 18)
                RowGroup(details.hardRules) { rule in ListRow(icon: .card, title: rule.title, subtitle: rule.note, trailing: .none) }
            }
            Card {
                button("Projects", .folder, "\(details.projectIds.count)") { sheet = .projects }
                if let browser = details.browserLabel {
                    RowDivider()
                    button("Browser", .globe, browser) { store.path.append(.monos(.browser(mono: mono))) }
                }
            }
            .padding(.top, 18)
        }
    }

    private func button(_ title: String, _ icon: IconName, _ value: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { ListRow(icon: icon, title: title, value: value) }.buttonStyle(RowButtonStyle())
    }

    private func access(_ summary: MonoSummary, _ catalog: ModelCatalog) -> some View {
        Menu {
            ForEach(catalog.accessModes.filter { $0.id != "full-access" }) { mode in
                Button { configure(.access(mode.id)) } label: {
                    if mode.id == catalog.access { Label(mode.label, systemImage: "checkmark") } else { Text(mode.label) }
                }
            }
            if catalog.access != "full-access" {
                Button("Full access…") { store.monoSheet = .fullAccess(summary) }
            }
        } label: {
            ListRow(icon: .shield, title: "Access", value: catalog.access == "auto-accept-edits" ? "Auto-accept edits" : catalog.accessLabel)
        }
    }

    private func subsessions(_ summary: MonoSummary, _ details: MonoDetails, _ catalog: ModelCatalog) -> some View {
        let same = "Same as \(summary.name)"
        let value = details.subsessionsModel.map { id in catalog.models.first { $0.id == id }?.name ?? id }
        return Menu {
            Button(same) { save(.subsessionsInherit) { $0.subsessionsModel = nil } }
            ForEach(catalog.models) { model in
                Button(model.name) { save(.subsessions(harness: model.harness, model: model.id)) { $0.subsessionsModel = model.id } }
            }
        } label: {
            ListRow(icon: .terminal, title: "Sessions it starts", value: value ?? same)
        }
    }

    private var projectsSheet: some View {
        SheetScaffold(title: "Projects", onDone: { sheet = nil }) {
            RowGroup(store.projectList) { project in
                let on = details?.projectIds.contains(project.id) == true
                Button {
                    save(on ? .removeProject(project.id) : .addProject(project.id)) { details in
                        if on { details.projectIds.removeAll { $0 == project.id } } else { details.projectIds.append(project.id) }
                    }
                } label: {
                    ListRow(icon: .folder, title: project.name, trailing: .check(on))
                }
                .buttonStyle(RowButtonStyle())
            }
        }
    }

    static func interval(_ minutes: Int) -> String { minutes == 0 ? "Off" : minutes < 60 ? "\(minutes) min" : "\(minutes / 60) h" }

    /// Shows the new value at once, and reads the Mono again when the computer refused it.
    private func save(_ change: MonoChange, _ apply: (inout MonoDetails) -> Void) {
        guard store.canAnswerNow, let backend = store.monosBackend else { return }
        if var next = details { apply(&next); details = next }
        Task {
            do { try await backend.update(change, mono: mono) } catch {
                store.toast = error.localizedDescription
                details = nil
                reload += 1
            }
        }
    }

    private func configure(_ change: SessionChange) {
        guard let composer = store.composer else { return }
        Task {
            do { try await composer.configure(change, in: box) } catch { store.toast = error.localizedDescription }
        }
    }
}

/// The name and look of a Mono.
struct MonoNameSheet: View {
    let store: AppStore
    let mono: MonoSummary
    let close: () -> Void
    @State private var name: String
    @State private var look: MonoLook
    @FocusState private var typing: Bool

    init(store: AppStore, mono: MonoSummary, close: @escaping () -> Void) {
        self.store = store
        self.mono = mono
        self.close = close
        _name = State(initialValue: mono.name)
        _look = State(initialValue: mono.look)
    }

    var body: some View {
        SheetScaffold(title: "Name and look", done: "Save", canDone: !name.trimmingCharacters(in: .whitespaces).isEmpty, cancel: ("Cancel", close), onDone: save) {
            MonoLookPicker(name: $name, look: $look, focus: $typing)
        }
    }

    private func save() {
        let name = name.trimmingCharacters(in: .whitespaces)
        let id = mono.id, old = mono, look = look
        store.monoChange("Saved") { backend in
            if name != old.name { try await backend.update(.name(name), mono: id) }
            if look != old.look { try await backend.update(.look(look), mono: id) }
        }
        close()
    }
}
