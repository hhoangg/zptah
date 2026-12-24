import SwiftUI

/// S212: why the list could not be saved.
enum SelectionNotice: Hashable, CaseIterable {
    case passkeyCancelled, needsControl, changed, offline, denied

    static func of(_ error: any Error, canControl: Bool) -> SelectionNotice? {
        guard let refused = error as? SendRefused else { return nil }
        return switch refused.code {
        case "forbidden", "denied": canControl ? .denied : .needsControl
        case "conflict", "stale", "not_found": .changed
        case "desktop_offline", "offline": .offline
        case "cancelled": .passkeyCancelled
        default: nil
        }
    }

    func banner(_ computer: String) -> Banner {
        switch self {
        case .passkeyCancelled: Banner(icon: .fingerprint, title: "Passkey was cancelled", subtitle: "Nothing was changed.", style: .warning)
        case .needsControl: Banner(icon: .lock, title: "This phone cannot add projects", subtitle: "It needs Control. It can remove some.", style: .warning)
        case .changed: Banner(icon: .refresh, title: "The list changed", subtitle: "Refresh and try again.", style: .warning)
        case .offline: Banner(icon: .computerOff, title: "\(computer) is offline", subtitle: "Try again when it is back.", style: .danger)
        case .denied: Banner(icon: .shieldAlert, title: "\(computer) did not allow this", subtitle: "Ask its owner to share it.", style: .danger)
        }
    }

    static func empty() -> Banner { Banner(icon: .folder, title: "No projects on this computer yet", subtitle: "Add one in zptah there.", style: .info) }
}

struct SelectionNoticesScreen: View {
    let store: AppStore

    var body: some View {
        Page(title: "On this phone", subtitle: store.computer.name, action: (.refresh, "Refresh", {})) {
            SectionLabel(title: "After Save")
            VStack(spacing: 12) {
                ForEach(SelectionNotice.allCases, id: \.self) { $0.banner(store.computer.name) }
            }
            SectionLabel(title: "Instead of the list").padding(.top, 20)
            SelectionNotice.empty()
        } footer: {
            WideButton(label: "Refresh", icon: .refresh) {}.padding(.horizontal, Metric.margin).padding(.bottom, 10)
        }
    }
}

/// S211: what this phone sees of the computer, opened from Settings. The first run has its own page (S24).
struct SelectionSettingsScreen: View {
    let store: AppStore
    @State private var original: PhoneSelection?
    @State private var selection: PhoneSelection?
    @State private var shareNewMonos = false
    @State private var notice: SelectionNotice?
    @State private var failed: String?
    @State private var saving = false
    @Environment(\.dismiss) private var dismiss

    private var canWiden: Bool { store.selectionBackend?.canWiden == true }

    var body: some View {
        Page(title: "On this phone", subtitle: store.computer.name, action: (.refresh, "Refresh", { Task { await load() } })) {
            if let selection {
                Text(canWiden ? "Adding something you do not share yet asks for your passkey, and \(store.computer.name) tells its owner."
                     : "This phone can only take away here. Add more in the web app, with your passkey.")
                    .type(.labelRegular, Tone.muted)
                if let notice { notice.banner(store.computer.name).padding(.top, 14) }
                if let failed { Banner(icon: .warning, title: "Not saved", subtitle: failed, style: .danger).padding(.top, 14) }
                if selection.projects.isEmpty {
                    SelectionNotice.empty().padding(.top, 14)
                } else {
                    SectionLabel(title: "Projects").padding(.top, 14)
                    SettingsCard {
                        SwitchRow(icon: .layers, title: "All projects, and new ones", isOn: allProjects)
                            .disabled(!canWiden && original?.grantedProjects != nil)
                        if self.selection?.shareNewProjects != true || canWiden {
                            ForEach(selection.projects) { item in
                                RowDivider()
                                row(item, path: \.projects, icon: .folder)
                            }
                        }
                    }
                }
                if !selection.monos.isEmpty {
                    SectionLabel(title: "Monos").padding(.top, 18)
                    SettingsCard {
                        SwitchRow(icon: .people, title: "All Monos, and new ones", isOn: allMonos)
                            .disabled(!canWiden && original?.grantedMonos != nil)
                        if shareNewMonos {
                            RowDivider()
                            ListRow(icon: .bot, title: selection.monos.map(\.name).joined(separator: ", "), subtitle: "Shared", trailing: .check(true))
                        } else {
                            ForEach(selection.monos) { item in
                                RowDivider()
                                row(item, path: \.monos, icon: .bot)
                            }
                        }
                    }
                }
            } else if let failed {
                EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not read it", message: failed).padding(.top, 80)
            } else {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            }
        } footer: {
            if selection != nil {
                WideButton(label: canWiden ? "Confirm and save" : "Save", icon: canWiden ? .fingerprint : nil,
                           disabled: saving || (!canWiden && selection == original)) { save() }
                    .padding(.horizontal, Metric.margin).padding(.bottom, 10)
            }
        }
        .task { await load() }
    }

    private var allProjects: Binding<Bool> {
        Binding(get: { selection?.shareNewProjects ?? false }, set: { on in
            selection?.shareNewProjects = on
            if on, let count = selection?.projects.count { for at in 0..<count { selection?.projects[at].picked = true } }
        })
    }

    private var allMonos: Binding<Bool> {
        Binding(get: { shareNewMonos }, set: { on in
            shareNewMonos = on
            if on, let count = selection?.monos.count { for at in 0..<count { selection?.monos[at].picked = true } }
        })
    }

    private func row(_ item: PhoneSelection.Item, path: WritableKeyPath<PhoneSelection, [PhoneSelection.Item]>, icon: IconName) -> some View {
        SettingsAction(icon: icon, title: item.name, subtitle: item.shared ? "Shared" : "Not shared", trailing: .check(item.picked)) {
            guard let at = selection?[keyPath: path].firstIndex(where: { $0.id == item.id }) else { return }
            selection?[keyPath: path][at].picked.toggle()
            if path == \PhoneSelection.projects, selection?.projects[at].picked == false { selection?.shareNewProjects = false }
        }
        .disabled(!canWiden && !item.shared)
    }

    private func load() async {
        notice = nil
        failed = nil
        guard let backend = store.selectionBackend else { failed = "This computer cannot be asked from here."; return }
        do {
            let read = try await backend.selection()
            original = read
            selection = read
            shareNewMonos = read.grantedMonos == nil
        } catch {
            selection = nil
            failed = error.localizedDescription
        }
    }

    private func save() {
        guard !saving, var edited = selection, let backend = store.selectionBackend else { return }
        saving = true
        // Every Mono picked with the switch off keeps the list as it is now, without new ones.
        if !shareNewMonos, edited.grantedMonos == nil, edited.monos.allSatisfy(\.picked) { edited.grantedMonos = edited.monos.map(\.id) }
        Task {
            defer { saving = false }
            do {
                try await backend.save(edited)
                store.succeeded = "Saved"
                store.toast = "Saved"
                await store.backend?.refresh()
                dismiss()
            } catch {
                notice = SelectionNotice.of(error, canControl: store.computer.canControl)
                failed = notice == nil ? error.localizedDescription : nil
            }
        }
    }
}
