import SwiftUI

/// S170, and S172 when the Chief is off.
struct ChiefDetailsScreen: View {
    let store: AppStore
    @State private var profile: ChiefProfile?
    @State private var machines: [ChiefMachine] = []
    @State private var off = false
    @State private var failure: String?
    @State private var reload = 0
    @State private var naming = false
    /// Holds the models the Chief can run.
    @State private var box = ChatStore(ChatRef(.mono, id: Chief.id, title: "Chief"))

    var body: some View {
        let name = profile?.name ?? store.chief?.name ?? "Chief"
        Page(title: name, subtitle: off ? store.computer.name : "Beta · \(store.computer.name)",
             action: off ? nil : (.refresh, "Refresh", { reload += 1 })) {
            if off {
                unavailable
            } else if let profile {
                content(profile)
            } else if let failure {
                Banner(icon: .warning, title: "Could not load", subtitle: failure, style: .danger)
            } else {
                HStack(spacing: 8) { Spinner(); Text("Asking \(store.computer.name)…").type(.meta, Tone.muted) }.frame(maxWidth: .infinity, minHeight: 60)
            }
        }
        .task(id: reload) { await load() }
        .bottomSheet(isPresented: $naming, height: 420) {
            if let profile { ChiefNameSheet(store: store, profile: profile) { naming = false; if let saved = $0 { self.profile = saved } } }
        }
    }

    private func load() async {
        guard let backend = store.chiefBackend else { failure = "Not available on this computer."; return }
        failure = nil
        do {
            let loaded = try await backend.chiefProfile()
            off = loaded == nil
            profile = loaded
        } catch {
            failure = error.localizedDescription
            return
        }
        guard !off else { return }
        machines = (try? await backend.chiefMachineList()) ?? []
        try? await store.composer?.loadCatalog(box)
    }

    private var unavailable: some View {
        VStack(spacing: 0) {
            PixelMono(store.chief?.look ?? MonoLook(.rocket, MonoLook.orange), size: 88).padding(.top, 83)
            Text("The Chief is off").type(.title).padding(.top, 24).accessibilityAddTraits(.isHeader)
            Text("Turn it on in zptah on \(store.computer.name).\nIt is also hidden when this phone sees\nonly some of your projects.")
                .type(.body, Tone.muted).multilineTextAlignment(.center).padding(.top, 8)
            if store.chiefBackend?.offersPhoneSelection == true {
                Button { store.toast = "Change this on \(store.computer.name)" } label: {
                    HStack(spacing: 8) { Icon(.folder, size: 18); Text("Change what this phone sees") }
                }
                .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                .padding(.top, 24)
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func content(_ profile: ChiefProfile) -> some View {
        let control = store.canAnswerNow
        return VStack(alignment: .leading, spacing: 0) {
            VStack(spacing: 0) {
                PixelMono(profile.look, size: 72)
                Text(profile.name).type(.title).padding(.top, 14).accessibilityAddTraits(.isHeader)
                Text(profile.status).type(.body, Tone.muted)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 2)
            Card {
                ListRow(icon: .computer, title: "Runs on", value: store.computer.name, trailing: .none)
                if !profile.runsWith.isEmpty {
                    RowDivider()
                    ListRow(icon: .account, title: profile.runsWithTitle, value: profile.runsWith, trailing: .none)
                }
                RowDivider()
                ListRow(icon: .arrowUp, title: "Send from this phone", value: profile.allowsSend ? "On" : "Off", trailing: .none)
                if !machines.isEmpty {
                    RowDivider()
                    Button { store.path.append(.chief(.machines)) } label: { ListRow(icon: .link, title: "Other machines", value: "\(machines.count)") }
                        .buttonStyle(RowButtonStyle())
                }
            }
            .padding(.top, 14)
            if control {
                Card {
                    Button { naming = true } label: { ListRow(icon: .palette, title: "Name and look", value: profile.name) }
                        .buttonStyle(RowButtonStyle())
                    RowDivider()
                    model(profile)
                    RowDivider()
                    SwitchRow(icon: .bell, title: "Tell me when delivered",
                              isOn: Binding(get: { profile.tellsWhenDelivered }, set: { save(.tellsWhenDelivered($0)) }))
                }
                .padding(.top, 18)
            }
            FootNote("Turn the Chief on or off on the computer.").padding(.top, 18)
        }
    }

    private func model(_ profile: ChiefProfile) -> some View {
        let models = box.catalog?.models ?? []
        let value = profile.model.map { id in models.first { $0.id == id }?.name ?? id } ?? "App default"
        return Menu {
            Button("App default") { save(.model(nil)) }
            ForEach(models) { model in
                Button { save(.model(model.id)) } label: {
                    if model.id == profile.model { Label(model.name, systemImage: "checkmark") } else { Text(model.name) }
                }
            }
        } label: {
            ListRow(icon: .sparkle, title: "Model", value: value)
        }
    }

    private func save(_ change: ChiefChange) {
        guard store.canAnswerNow, let backend = store.chiefBackend else { store.toast = "\(store.computer.name) cannot be changed from here now"; return }
        Task {
            do { profile = try await backend.updateChief(change) } catch { store.toast = error.localizedDescription }
        }
    }
}

private struct ChiefNameSheet: View {
    let store: AppStore
    let close: (ChiefProfile?) -> Void
    @State private var name: String
    @State private var look: MonoLook
    private let was: ChiefProfile
    @FocusState private var typing: Bool

    init(store: AppStore, profile: ChiefProfile, close: @escaping (ChiefProfile?) -> Void) {
        self.store = store
        self.close = close
        was = profile
        _name = State(initialValue: profile.name)
        _look = State(initialValue: profile.look)
    }

    var body: some View {
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        SheetScaffold(title: "Name and look", done: "Save", canDone: !trimmed.isEmpty, cancel: ("Cancel", { close(nil) }), onDone: save) {
            MonoLookPicker(name: $name, look: $look, focus: $typing)
        }
    }

    private func save() {
        guard let backend = store.chiefBackend else { close(nil); return }
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        Task {
            do {
                var saved: ChiefProfile?
                if trimmed != was.name { saved = try await backend.updateChief(.name(trimmed)) }
                if look != was.look { saved = try await backend.updateChief(.look(look)) }
                close(saved)
            } catch {
                store.toast = error.localizedDescription
                close(nil)
            }
        }
    }
}
