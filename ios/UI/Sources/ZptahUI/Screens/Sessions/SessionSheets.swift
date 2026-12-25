import SwiftUI

/// The sheets of part 3.9: filter (S193), project, a session's actions (S63), rename and folder (S64), archive (S65,
/// S191), delete (S190) and a folder's actions (S196).
struct SessionSheetView: View {
    let store: AppStore
    let sheet: SessionSheet

    var body: some View {
        switch sheet {
        case .filter: FilterSheet(store: store, close: close)
        case .project: ProjectSheet(store: store, close: close)
        case .switchComputer: SwitchComputerSheet(store: store, close: close)
        case .revokeLink(let peer): RevokeLinkSheet(store: store, peer: peer, close: close)
        case .linkComputer: LinkComputerSheet(store: store, close: close)
        case .actions(let session): SessionActionsSheet(store: store, session: session, close: close)
        case .edit(let session): SessionEditSheet(store: store, session: session, close: close)
        case .archive(let session): ArchiveSheet(store: store, session: session, close: close)
        case .delete(let session): DeleteSheet(store: store, session: session, close: close)
        case .folder(let folder): FolderSheet(store: store, folder: folder, close: close)
        case .renameFolder(let folder): FolderNameSheet(store: store, folder: folder, close: close)
        }
    }

    private func close() { store.sessionSheet = nil }
}

/// After a session left the list, nothing that is open may still show it.
extension AppStore {
    func leave(_ session: SessionSummary) {
        path.removeAll { $0 == .chat(session.chat) }
        swipedSession = nil
    }
}

private struct FilterSheet: View {
    let store: AppStore
    let close: () -> Void
    @State private var all = false

    var body: some View {
        let filter = store.sessionFilter
        SheetScaffold(title: "Filter", cancel: ("Clear", { set(SessionFilter(project: filter.project)) }), onDone: close) {
            VStack(alignment: .leading, spacing: 0) {
                RowGroup([false, true], id: \.self) { working in
                    Button {
                        store.sessionFilter.workingOnly = working
                    } label: {
                        ListRow(icon: working ? .spinner : .list, title: working ? "Working now" : "All sessions", trailing: .check(filter.workingOnly == working))
                    }
                    .buttonStyle(RowButtonStyle())
                }
                SectionLabel(title: "Agents").padding(.top, 24)
                VStack(spacing: 0) {
                    let shown = all ? Agents.all : Array(Agents.all.prefix(Agents.first))
                    RowGroup(shown.map(\.id), id: \.self) { id in
                        let on = !filter.hiddenAgents.contains(id)
                        Button {
                            var next = store.sessionFilter
                            if on { next.hiddenAgents.insert(id) } else { next.hiddenAgents.remove(id) }
                            set(next)
                        } label: {
                            ListRow(icon: id == "claude" ? .sparkle : id == "codex" ? .code : .terminal, title: Agents.all.first { $0.id == id }?.name ?? id, trailing: .check(on))
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                    if !all {
                        Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset)
                        Button { all = true } label: { ListRow(icon: .more, title: "More agents", value: "\(Agents.all.count - Agents.first)") }
                            .buttonStyle(RowButtonStyle())
                    }
                }
                .background(Tone.surface)
                .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                Text("Kept on this phone, for every project.").type(.meta, Tone.muted).padding(.top, 12).padding(.horizontal, 4)
            }
        }
    }

    private func set(_ filter: SessionFilter) {
        store.sessionFilter = filter
        store.marks.hiddenAgents = filter.hiddenAgents
    }
}

private struct ProjectSheet: View {
    let store: AppStore
    let close: () -> Void

    var body: some View {
        SheetScaffold(title: "Project", onDone: close) {
            RowGroup([nil] + store.projects.map(Optional.some), id: \.self) { project in
                Button {
                    store.sessionFilter.project = project
                    close()
                } label: {
                    ListRow(icon: project == nil ? .layers : .folder, title: project ?? "All projects", trailing: .check(store.sessionFilter.project == project))
                }
                .buttonStyle(RowButtonStyle())
            }
        }
    }
}

private struct SessionActionsSheet: View {
    let store: AppStore
    let session: SessionSummary
    let close: () -> Void

    private struct Action: Identifiable {
        let id: String
        let icon: IconName
        let title: String
        var value: String?
        var color = Tone.text
        let run: () -> Void
    }

    var body: some View {
        let backend = store.sessionsBackend
        let control = store.canAnswerNow && backend != nil
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(session.title).type(.headline).lineLimit(2).accessibilityAddTraits(.isHeader)
                    Text(session.subtitle).type(.meta, Tone.muted).lineLimit(1)
                }
                .padding(.horizontal, 4)
                .padding(.top, 12)
                if backend?.offersProjectPages == true {
                    group([
                        Action(id: "files", icon: .folder, title: "Files") { open(.files(.project(session.projectRef, tab: .files))) },
                        Action(id: "changes", icon: .code, title: "Changes", value: backend?.changes(of: session)) { open(.files(.project(session.projectRef, tab: .changes))) },
                        Action(id: "git", icon: .pr, title: "Git and pull request") { open(.files(.project(session.projectRef, tab: .git))) },
                    ])
                }
                group([
                    control ? Action(id: "rename", icon: .edit, title: "Rename") { store.sessionSheet = .edit(session) } : nil,
                    control ? Action(id: "move", icon: .folder, title: "Move to folder") { store.sessionSheet = .edit(session) } : nil,
                    control && backend?.offersCloudMove == true && !session.isCloud
                        ? Action(id: "cloud", icon: .cloud, title: "Move to the cloud") {
                            close()
                            store.cloud.sheet = .move(session: session.id, project: session.projectId, title: session.title)
                        } : nil,
                    control && store.cloudBackend?.canMoveSessions == true && session.isCloud
                        ? Action(id: "back", icon: .computer, title: "Continue on \(store.computer.name)") {
                            close()
                            store.cloud.sheet = .moveBack(session: session.id)
                        } : nil,
                    Action(id: "copy", icon: .copy, title: "Copy session ID") {
                        UIPasteboard.general.string = session.id
                        close()
                        store.toast = "Copied"
                    },
                    backend?.allowedActionCount(of: session).map { count in
                        Action(id: "allowed", icon: .shieldCheck, title: "Allowed actions", value: "\(count)") { open(.approvals(.allowed(.session(session.chat)))) }
                    },
                ].compactMap { $0 })
                if control {
                    group([
                        Action(id: "archive", icon: .archive, title: "Archive") { store.sessionSheet = .archive(session) },
                        // The computer refuses to delete a cloud session from a phone: that would leave its instance behind.
                        session.isCloud ? nil : Action(id: "delete", icon: .trash, title: "Delete", color: Tone.danger) { store.sessionSheet = .delete(session) },
                    ].compactMap { $0 })
                    if session.isCloud { FootNote("Delete a cloud session on \(store.computer.name).") }
                }
            }
            .padding(.horizontal, Metric.margin)
            .padding(.bottom, 8)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    private func open(_ route: AppStore.Route) {
        close()
        store.path.append(route)
    }

    private func group(_ actions: [Action]) -> some View {
        RowGroup(actions, id: \.id, fill: Tone.raised) { action in
            Button(action: action.run) {
                ActionRow(icon: action.icon, title: action.title, value: action.value, color: action.color)
            }
            .buttonStyle(RowButtonStyle())
        }
    }
}

/// A row of a menu: no chevron, and a destructive one is red throughout.
private struct ActionRow: View {
    let icon: IconName
    let title: String
    var value: String?
    var color = Tone.text

    var body: some View {
        HStack(spacing: 14) {
            Icon(icon).foregroundStyle(color)
            Text(title).type(.row, color).frame(maxWidth: .infinity, alignment: .leading)
            if let value { Text(value).type(.labelRegular, Tone.muted) }
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 54)
        .accessibilityElement(children: .combine)
    }
}

/// The text field of the sheets (S64).
struct SheetField: View {
    let label: String
    @Binding var text: String
    var limit = 200
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(label).type(.metaMedium, Tone.muted)
            TextField("", text: $text)
                .focused($focused)
                .type(.body)
                .tint(Tone.accent)
                .padding(.horizontal, 16)
                .frame(minHeight: 50)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous).strokeBorder(focused ? Tone.accent : Tone.border, lineWidth: 1))
                .accessibilityLabel(label)
                .onChange(of: text) { if text.count > limit { text = String(text.prefix(limit)) } }
        }
        .task {
            try? await Task.sleep(for: .milliseconds(450))
            focused = true
        }
    }
}

private struct SessionEditSheet: View {
    let store: AppStore
    let session: SessionSummary
    let close: () -> Void
    @State private var name: String
    @State private var folder: String?
    /// The name of a folder about to be made; `nil` while none is.
    @State private var newFolder: String?

    init(store: AppStore, session: SessionSummary, close: @escaping () -> Void) {
        self.store = store
        self.session = session
        self.close = close
        _name = State(initialValue: session.title)
        _folder = State(initialValue: store.folders.first { $0.sessionIds.contains(session.id) }?.id)
    }

    private var folders: [SessionFolder] { store.folders.filter { $0.projectId == session.projectId } }

    var body: some View {
        SheetScaffold(title: "Rename and folder", done: "Save", canDone: !trimmed.isEmpty, cancel: ("Cancel", close), onDone: save) {
            VStack(alignment: .leading, spacing: 0) {
                SheetField(label: "Name", text: $name)
                HStack {
                    Text("Folder").type(.metaMedium, Tone.muted)
                    Spacer()
                    Button { newFolder = newFolder == nil ? "" : nil } label: {
                        Text(newFolder == nil ? "New folder" : "Cancel new folder").type(.metaMedium, Tone.accent).touchTarget(height: 18)
                    }
                    .buttonStyle(PressableStyle())
                }
                .padding(.horizontal, 4)
                .padding(.top, 16)
                .padding(.bottom, 8)
                if newFolder != nil {
                    SheetField(label: "Folder name", text: Binding(get: { newFolder ?? "" }, set: { newFolder = $0 }), limit: 100)
                } else {
                    RowGroup([nil] + folders.map(Optional.some), id: \.?.id) { item in
                        Button { folder = item?.id } label: {
                            ListRow(
                                icon: item == nil ? .close : .folder, title: item?.name ?? "No folder",
                                subtitle: item.map { Format.plural($0.sessionIds.count, "session") }, trailing: item == nil ? .none : .check(folder == item?.id)
                            )
                        }
                        .buttonStyle(RowButtonStyle())
                        .accessibilityAddTraits(folder == item?.id ? .isSelected : [])
                    }
                }
            }
        }
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func save() {
        let title = trimmed
        let was = store.folders.first { $0.sessionIds.contains(session.id) }?.id
        let made = newFolder?.trimmingCharacters(in: .whitespacesAndNewlines)
        let target = folders.first { $0.id == folder }
        let moves = made == nil && folder != was
        close()
        guard title != session.title || moves || made?.isEmpty == false else { return }
        store.change("Saved") { backend in
            if title != session.title { try await backend.rename(session, to: title) }
            if let made, !made.isEmpty { try await backend.createFolder(made, with: session) } else if moves { try await backend.move(session, to: target) }
        }
    }
}

private struct ArchiveSheet: View {
    let store: AppStore
    let session: SessionSummary
    let close: () -> Void
    @State private var stops = true

    var body: some View {
        ConfirmSheet(
            icon: .archive, color: Tone.text, fill: Tone.raised, title: "Archive this session?",
            message: session.isCloud
                ? "\(session.title) moves out of the list. It stays on your computer."
                : "It moves out of the list and stays on \(store.computer.name). Bring it back from there.",
            messageAlignment: session.isCloud ? .leading : .center
        ) {
            if session.isCloud {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(title: "Instance after archiving")
                    RowGroup([true, false], id: \.self, fill: Tone.raised) { stop in
                        Button { stops = stop } label: {
                            ListRow(
                                icon: stop ? .stop : .play, title: stop ? "Stop instance" : "Keep instance running",
                                subtitle: stop ? "Billing stops once it has stopped. Refused while another session is running on it." : ["It keeps billing", store.sessionsBackend?.hourlyPrice(of: session)].compactMap { $0 }.joined(separator: ", "), trailing: .check(stops == stop)
                            )
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                }
                .padding(.top, 16)
            }
        } buttons: {
            Button(session.isCloud ? "Archive session" : "Archive") {
                close()
                if session.isCloud {
                    store.archiveCloud(session, stop: stops)
                } else {
                    store.change("Archived") { [weak store] backend in
                        try await backend.archive(session, stopInstance: nil)
                        store?.leave(session)
                    }
                }
            }
            .buttonStyle(PillButtonStyle(height: 50))
            Button("Cancel", action: close).buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        }
    }
}

private struct DeleteSheet: View {
    let store: AppStore
    let session: SessionSummary
    let close: () -> Void

    var body: some View {
        ConfirmSheet(
            icon: .trash, color: Tone.danger, fill: Tone.dangerFill, title: "Delete this session?",
            message: "\(session.title) is deleted on \(store.computer.name). This cannot be undone."
        ) {} buttons: {
            Button("Delete") {
                close()
                store.change("Deleted") { [weak store] backend in
                    try await backend.delete(session)
                    store?.leave(session)
                }
            }
            .buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
            Button("Keep it", action: close).buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        }
    }
}

private struct FolderSheet: View {
    let store: AppStore
    let folder: SessionFolder
    let close: () -> Void

    var body: some View {
        ConfirmSheet(
            icon: .folder, color: Tone.warning, fill: Tone.warningFill, title: "Ungroup this folder?",
            message: "\(folder.name) is removed on \(store.computer.name). Its \(Format.plural(folder.sessionIds.count, "session")) \(folder.sessionIds.count == 1 ? "stays" : "stay") in the list."
        ) {
            Button { store.sessionSheet = .renameFolder(folder) } label: { ListRow(icon: .edit, title: "Rename the folder") }
                .buttonStyle(RowButtonStyle())
                .background(Tone.raised)
                .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                .padding(.top, 20)
        } buttons: {
            Button("Ungroup") {
                close()
                store.change("Ungrouped") { try await $0.ungroup(folder) }
            }
            .buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
            Button("Keep the folder", action: close).buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        }
    }
}

private struct FolderNameSheet: View {
    let store: AppStore
    let folder: SessionFolder
    let close: () -> Void
    @State private var name: String

    init(store: AppStore, folder: SessionFolder, close: @escaping () -> Void) {
        self.store = store
        self.folder = folder
        self.close = close
        _name = State(initialValue: folder.name)
    }

    var body: some View {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        SheetScaffold(title: "Rename the folder", done: "Save", canDone: !trimmed.isEmpty, cancel: ("Cancel", close), onDone: {
            close()
            if trimmed != folder.name { store.change("Saved") { try await $0.rename(folder, to: trimmed) } }
        }) {
            SheetField(label: "Name", text: $name, limit: 100)
        }
    }
}
