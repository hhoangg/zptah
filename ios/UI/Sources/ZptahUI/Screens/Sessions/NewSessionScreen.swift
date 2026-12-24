import SwiftUI

/// S60 New session, with "Where it runs" (S61). Only what the computer offered can be chosen; the rest is left to it.
struct NewSessionScreen: View {
    let store: AppStore
    @State private var draft = NewSessionDraft(projectId: "")
    @State private var options: NewSessionOptions?
    @State private var failure: String?
    @State private var starting = false
    @State private var sheet: Picker?
    /// Holds the words, files and dictation of the first message, as a chat does.
    @State private var box = ChatStore(ChatRef(.session, id: "new", title: "New session"))
    @State private var dictation = Dictation()
    @State private var adding = false
    /// The request that waits for the answer to "it may start a second one".
    @State private var second: NewSessionDraft?
    @State private var source: AttachmentSource?
    @FocusState private var typing: Bool
    @Environment(\.dismiss) private var dismiss

    enum Picker: String, Identifiable { case project, place, workspace, account, model; var id: String { rawValue } }

    var body: some View {
        Page(title: "New session", subtitle: store.computer.name) {
            Text("What should we work on?").type(.title).padding(.top, 6).accessibilityAddTraits(.isHeader)
            if !store.canAnswerNow {
                Banner(icon: .keyhole, title: "Sessions cannot be started now", subtitle: store.computer.status == .online ? "This phone can read only." : "\(store.computer.name) is out of reach.", style: .warning)
                    .padding(.top, 16)
            } else if store.projectList.isEmpty {
                Banner(icon: .folder, title: "No project is shared here", subtitle: "Choose the projects on \(store.computer.name).", style: .warning).padding(.top, 16)
            } else {
                rows.padding(.top, 16)
                VStack(spacing: 0) {
                    Toggle(isOn: Binding(get: { store.opensNewSession }, set: { store.opensNewSession = $0 })) {
                        HStack(spacing: 14) { Icon(.external); Text("Open after starting").type(.row) }
                    }
                    .toggleStyle(PillToggleStyle())
                    .padding(.horizontal, 16)
                    .frame(minHeight: 54)
                }
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                .padding(.top, 18)
                if store.unconfirmedStart != nil, !starting { unconfirmed.padding(.top, 14) }
                if let failure {
                    Banner(icon: .warning, title: "Could not start", subtitle: failure, style: .danger).padding(.top, 14)
                }
                NoticeList(notices: box.notices) {}.padding(.top, box.notices.isEmpty ? 0 : 14)
            }
        } footer: {
            if store.canAnswerNow, !store.projectList.isEmpty { composer }
        }
        .bottomSheet(item: $sheet, height: height) { picker in pickerSheet(picker) }
        .confirmationDialog("Add", isPresented: $adding, titleVisibility: .hidden) {
            Button("Photo library") { source = .photos }
            Button("Choose a file") { source = .files }
        }
        .attachmentPicker($source, chat: box)
        .confirmationDialog("This may start a second session", isPresented: Binding(get: { second != nil }, set: { if !$0 { second = nil } }),
                            titleVisibility: .visible, presenting: second) { changed in
            Button("See sessions", action: seeSessions)
            Button("Start anyway") { run(changed) }
        } message: { _ in
            Text("You changed something, and the first one may have started. Check the sessions first.")
        }
        .onAppear(perform: begin)
        .task(id: draft.projectId) { await load() }
        .onDisappear { if box.dictation != nil { dictation.stop(box) } }
    }

    private var unconfirmed: some View {
        VStack(alignment: .leading, spacing: 10) {
            Banner(icon: .warning, title: "Not known whether it started", subtitle: "Check the sessions first. Try again repeats exactly that request.", style: .warning)
            WideButton(label: "See sessions", variant: .secondary, action: seeSessions)
            WideButton(label: "Try again", icon: .refresh, variant: .secondary) { if let kept = store.unconfirmedStart { run(kept) } }
            Button("Forget that request") { store.unconfirmedStart = nil }
                .font(.footnote)
                .foregroundStyle(Tone.muted)
                .frame(maxWidth: .infinity, minHeight: 32)
        }
    }

    private func seeSessions() {
        store.path = []
        store.tab = .sessions
    }

    private func begin() {
        guard draft.projectId.isEmpty else { return }
        // Back on the page: what may have started is shown as it was asked.
        if let kept = store.unconfirmedStart {
            draft = kept
            box.draft = kept.text
            box.attachments = kept.attachments
            return
        }
        let name = store.sessionFilter.project ?? store.sessions.max(by: { $0.at < $1.at })?.project
        draft.projectId = (store.projectList.first { $0.name == name } ?? store.projectList.first)?.id ?? ""
        box.draft = store.drafts[box.ref] ?? ""
        box.wantsKeyboard = true
    }

    private func load() async {
        guard !draft.projectId.isEmpty, let backend = store.sessionsBackend else { return }
        options = nil
        failure = nil
        do {
            let loaded = try await backend.newSessionOptions(projectId: draft.projectId)
            guard !Task.isCancelled else { return }
            options = loaded
            box.catalog = loaded.catalog
            // The picks of a request that may have run stay as they were sent.
            let kept = draft == store.unconfirmedStart
            if let catalog = loaded.catalog, !kept {
                draft.harness = catalog.harness
                draft.model = catalog.model
                draft.settings = catalog.settings
                draft.access = catalog.access
                draft.account = catalog.account
                if let computer = store.computerSettingsBackend?.computerKey { SessionDefault.read(computer).apply(to: &draft, catalog: catalog) }
            }
            if !kept, draft.cloud == nil, let preset = loaded.presetCloud { draft.cloud = preset }
            if !kept, loaded.presetNewWorktree { draft.workspace = .newWorktree }
            if loaded.presetPlaceSheet { box.wantsKeyboard = false; sheet = .place }
        } catch {
            guard !Task.isCancelled else { return }
            failure = error.localizedDescription
        }
        if box.wantsKeyboard {
            try? await Task.sleep(for: .milliseconds(450))
            if !Task.isCancelled, sheet == nil { typing = true; box.wantsKeyboard = false }
        }
    }

    private var project: ProjectSummary? { store.projectList.first { $0.id == draft.projectId } }

    private var rows: some View {
        let catalog = options?.catalog
        var list: [(Picker, IconName, String, String)] = [
            (.project, .folder, "Project", project?.name ?? ""),
            (.place, draft.cloud == nil ? .computer : .cloud, "Where it runs", draft.cloud.map { CloudTarget.name($0.kind) } ?? "This computer"),
        ]
        if draft.cloud == nil { list.append((.workspace, .branch, "Workspace", workspaceName)) }
        if let catalog, let account = catalog.usableAccounts.first(where: { $0.id == draft.account }) {
            list.append((.account, .account, "Account", account.label))
        }
        return RowGroup(list, id: \.0) { item in
            Button { typing = false; sheet = item.0 } label: { ListRow(icon: item.1, title: item.2, value: item.3) }
                .buttonStyle(RowButtonStyle())
        }
    }

    private var workspaceName: String {
        switch draft.workspace {
        case .folder: "Project folder"
        case .newWorktree: "New worktree"
        case .worktree(let path): options?.worktrees.first { $0.path == path }?.name ?? "Worktree"
        }
    }

    private var composer: some View {
        VStack(spacing: 0) {
            if let heard = box.dictation {
                DictationCard(text: heard.text).padding(.bottom, 16)
                DictationBar(state: heard) { dictation.stop(box) }
            } else {
                Composer(
                    text: Binding(get: { box.draft }, set: { box.draft = $0; store.drafts[box.ref] = $0 }),
                    placeholder: "Describe the task",
                    isWorking: false,
                    canSend: canStart,
                    blocked: nil,
                    attachments: box.attachments,
                    model: shownCatalog?.modelLabel,
                    access: shownCatalog?.accessLabel,
                    onSend: start,
                    onStop: {},
                    onAttach: { adding = true },
                    onDictate: { Task { typing = false; await dictation.start(box) } },
                    onModel: { typing = false; sheet = .model },
                    onRemove: { file in box.attachments.removeAll { $0.id == file.id } },
                    focus: $typing
                )
            }
        }
        .padding(.bottom, typing ? 8 : 2)
    }

    /// The catalog with the picks of this draft.
    private var shownCatalog: ModelCatalog? {
        guard var catalog = options?.catalog else { return nil }
        catalog.harness = draft.harness ?? catalog.harness
        catalog.model = draft.model ?? catalog.model
        catalog.settings = draft.settings
        catalog.access = draft.access ?? catalog.access
        catalog.account = draft.account
        return catalog
    }

    private var canStart: Bool {
        !starting && !draft.projectId.isEmpty && (!box.attachments.isEmpty || !box.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    private func start() {
        guard canStart else { return }
        var draft = draft
        draft.text = box.draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft.attachments = box.attachments
        if store.mayStartAnother(draft) { second = draft } else { run(draft) }
    }

    private func run(_ draft: NewSessionDraft) {
        guard !starting, store.canAnswerNow else { return }
        starting = true
        failure = nil
        Task {
            defer { starting = false }
            do {
                let chat = try await store.startSession(draft)
                box.draft = ""
                box.attachments = []
                store.drafts[box.ref] = nil
                if store.opensNewSession, let chat {
                    store.path.removeAll { $0 == .sessions(.new) }
                    store.open(chat)
                } else {
                    store.succeeded = "Session started"
                    store.toast = "Session started"
                    dismiss()
                }
            } catch let refused as SendRefused where refused.code == "timeout" {
                // The page says it, with what can be done.
                failure = nil
            } catch {
                failure = error.localizedDescription
            }
        }
    }

    private func height(_ picker: Picker) -> CGFloat {
        switch picker {
        case .place: 664
        case .model: 640
        default: 420
        }
    }

    @ViewBuilder private func pickerSheet(_ picker: Picker) -> some View {
        let close = { sheet = nil }
        switch picker {
        case .project:
            SheetScaffold(title: "Project", onDone: close) {
                RowGroup(store.projectList) { item in
                    Button {
                        if item.id != draft.projectId { draft = NewSessionDraft(projectId: item.id) }
                        close()
                    } label: { ListRow(icon: .folder, title: item.name, subtitle: item.branch, trailing: .check(item.id == draft.projectId)) }
                        .buttonStyle(RowButtonStyle())
                }
            }
        case .place:
            PlaceSheet(store: store, draft: $draft, options: options, close: close)
        case .workspace:
            SheetScaffold(title: "Workspace", onDone: close) {
                RowGroup(workspaces, id: \.0) { item in
                    Button { draft.workspace = item.0; close() } label: {
                        ListRow(icon: .branch, title: item.1, subtitle: item.2, trailing: .check(draft.workspace == item.0))
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
        case .account:
            SheetScaffold(title: "Account", onDone: close) {
                RowGroup(shownCatalog?.usableAccounts ?? []) { account in
                    Button { draft.account = account.id; close() } label: { ListRow(icon: .account, title: account.label, trailing: .check(draft.account == account.id)) }
                        .buttonStyle(RowButtonStyle())
                }
            }
        case .model:
            SheetScaffold(title: "Model and access", onDone: close) { modelRows }
        }
    }

    private var workspaces: [(NewSessionDraft.Workspace, String, String?)] {
        [(.folder, "Project folder", project?.branch), (.newWorktree, "New worktree", "A copy of the project for this session")]
            + (options?.worktrees ?? []).map { (.worktree($0.path), $0.name, $0.path) }
    }

    @ViewBuilder private var modelRows: some View {
        if let catalog = shownCatalog {
            VStack(alignment: .leading, spacing: 8) {
                RowGroup(catalog.models) { model in
                    Button {
                        draft.model = model.id
                        draft.harness = model.harness
                        draft.settings = [:]
                    } label: { ListRow(icon: .sparkle, title: model.name, trailing: .check(model.id == catalog.model)) }
                        .buttonStyle(RowButtonStyle())
                }
                if let key = catalog.current?.effortKey, let efforts = catalog.current?.efforts, !efforts.isEmpty {
                    SectionLabel(title: "Effort").padding(.top, 10)
                    RowGroup(efforts) { effort in
                        Button { draft.settings[key] = effort.id } label: { ListRow(icon: .bolt, title: effort.label, trailing: .check(effort.id == catalog.effort)) }
                            .buttonStyle(RowButtonStyle())
                    }
                }
                if !catalog.accessModes.isEmpty {
                    SectionLabel(title: "Access").padding(.top, 10)
                    RowGroup(catalog.accessModes) { mode in
                        Button { draft.access = mode.id } label: { ListRow(icon: .shield, title: mode.label, trailing: .check(mode.id == catalog.access)) }
                            .buttonStyle(RowButtonStyle())
                    }
                }
            }
        } else {
            Text("\(store.computer.name) sent no models. It uses its default.").type(.meta, Tone.muted)
        }
    }
}

/// S61. A cloud place is offered only when the computer says it is ready.
private struct PlaceSheet: View {
    let store: AppStore
    @Binding var draft: NewSessionDraft
    let options: NewSessionOptions?
    let close: () -> Void
    @State private var choosing: Field?

    private enum Field: Hashable { case instance, branch, size }

    var body: some View {
        let kinds = options?.cloud?.kinds.filter(\.ready) ?? []
        SheetScaffold(title: "Where it runs", onDone: close) {
            VStack(alignment: .leading, spacing: 0) {
                RowGroup([nil] + kinds.map(Optional.some), id: \.?.id) { kind in
                    Button {
                        draft.cloud = kind.map { CloudTarget(kind: $0.id) }
                        choosing = nil
                        if kind == nil { close() }
                    } label: {
                        ListRow(
                            icon: kind == nil ? .computer : kind?.id == "codespace" ? .server : .cloud, title: kind.map { CloudTarget.name($0.id) } ?? "This computer",
                            subtitle: kind == nil ? "\(store.computer.name) · free" : kind?.price, trailing: .check(draft.cloud?.kind == kind?.id)
                        )
                    }
                    .buttonStyle(RowButtonStyle())
                }
                if options?.cloudOff == true {
                    Banner(icon: .keyhole, title: "Cloud start is off", subtitle: "Turn it on in \(store.computer.name)'s settings.", style: .warning).padding(.top, 14)
                } else if kinds.isEmpty, options != nil {
                    Banner(icon: .cloudOff, title: "No cloud is ready", subtitle: "Sessions start on \(store.computer.name).", style: .warning).padding(.top, 14)
                }
                if let target = draft.cloud { cloud(target) }
            }
        }
    }

    private func cloud(_ target: CloudTarget) -> some View {
        let offer = options?.cloud
        let sandbox = target.kind == "sandbox"
        let sizes = sandbox ? offer?.sizes ?? [] : offer?.machines ?? []
        let size = sizes.first { $0.id == (sandbox ? target.size : target.machine) }
        var rows: [(Field, IconName, String, String)] = [(.instance, .server, "Instance", target.instance ?? "New instance")]
        rows.append((.branch, .branch, "Branch", target.branch ?? "Default branch"))
        if !sizes.isEmpty { rows.append((.size, .cpu, sandbox ? "Size" : "Machine", size?.label ?? "Default")) }
        return VStack(alignment: .leading, spacing: 0) {
            SectionLabel(title: sandbox ? "Sandbox" : "Codespace").padding(.top, 18)
            RowGroup(rows, id: \.0) { row in
                Button { choosing = choosing == row.0 ? nil : row.0 } label: { ListRow(icon: row.1, title: row.2, value: row.3) }
                    .buttonStyle(RowButtonStyle())
            }
            // The choices of the row that was tapped open under the group.
            if choosing == .branch {
                choices([("", "Default branch")] + (offer?.branches ?? []).map { ($0, $0) }, on: target.branch ?? "") { draft.cloud?.branch = $0.isEmpty ? nil : $0 }
            } else if choosing == .size {
                choices(sizes.map { ($0.id, $0.label) }, on: size?.id ?? "") { if sandbox { draft.cloud?.size = $0 } else { draft.cloud?.machine = $0 } }
            } else if choosing == .instance {
                Text("A new instance is made for this session.").type(.meta, Tone.muted).padding(.top, 10).padding(.horizontal, 4)
            }
            Text("A running instance bills until it stops. Costs are estimates.").type(.meta, Tone.muted).padding(.top, 18)
            Button(sandbox ? "Use this sandbox" : "Use this codespace", action: close).buttonStyle(PillButtonStyle(height: 50)).padding(.top, 14)
        }
    }

    private func choices(_ values: [(String, String)], on: String, pick: @escaping (String) -> Void) -> some View {
        RowGroup(values, id: \.0, fill: Tone.raised) { value in
            Button { pick(value.0); choosing = nil } label: { ListRow(icon: .check, title: value.1, iconColor: value.0 == on ? Tone.accent : .clear, trailing: .none) }
                .buttonStyle(RowButtonStyle())
        }
        .padding(.top, 10)
    }
}
