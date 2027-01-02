import SwiftUI

/// Skills and commands (S32).
struct CommandsSheet: View {
    let store: AppStore
    let chat: ChatStore
    let close: () -> Void
    @State private var items: [SlashItem]?
    @State private var search = ""
    @State private var failed: String?

    var body: some View {
        SheetScaffold(title: "Skills and commands", onDone: close) {
            VStack(alignment: .leading, spacing: 18) {
                HStack(spacing: 10) {
                    Icon(.search, size: 18).foregroundStyle(Tone.muted)
                    TextField("", text: $search, prompt: Text("Search skills").foregroundStyle(Tone.muted))
                        .type(.body)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .accessibilityLabel("Search skills")
                }
                .padding(.horizontal, 16)
                .frame(minHeight: 44)
                .background(Tone.surface, in: Capsule())
                .padding(.bottom, -2)

                if let failed {
                    Text(failed).type(.meta, Tone.danger)
                } else if items == nil {
                    HStack(spacing: 8) {
                        Spinner()
                        Text("Asking \(store.computer.name)…").type(.meta, Tone.muted)
                    }
                } else if shown.isEmpty {
                    Text("Nothing matches.").type(.meta, Tone.muted)
                } else {
                    section("Modes", shown.filter { !$0.isSkill && ($0.isMode || $0.id == "btw") })
                    section("Session", shown.filter { !$0.isSkill && !$0.isMode && $0.id != "btw" })
                    section("Skills", shown.filter(\.isSkill))
                }
            }
        }
        .task {
            do { items = try await store.composer?.commands(for: chat) ?? [] } catch { failed = error.localizedDescription }
        }
    }

    private var shown: [SlashItem] {
        (items ?? []).filter { item in
            // Operator and orchestrator are set up on the computer; folders need a backend that moves sessions.
            !["operator", "orchestrator"].contains(item.id)
                && (item.id != "folder" || store.composer?.canAddToFolder == true)
                && (search.isEmpty || item.label.localizedCaseInsensitiveContains(search) || item.detail.localizedCaseInsensitiveContains(search))
        }
    }

    @ViewBuilder private func section(_ title: String, _ items: [SlashItem]) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                SectionLabel(title: title)
                RowGroup(items) { item in row(item) }
            }
        }
    }

    @ViewBuilder private func row(_ item: SlashItem) -> some View {
        if item.isMode, item.available {
            Toggle(isOn: Binding(get: { isOn(item) }, set: { set(item, $0) })) {
                HStack(spacing: 14) {
                    Icon(icon(item))
                    words(item)
                }
            }
            .toggleStyle(PillToggleStyle())
            .padding(.horizontal, 16)
            .frame(minHeight: 66)
        } else {
            Button { run(item) } label: {
                HStack(spacing: 14) {
                    Icon(icon(item))
                    words(item)
                }
                .padding(.horizontal, 16)
                .frame(maxWidth: .infinity, minHeight: 66, alignment: .leading)
            }
            .buttonStyle(RowButtonStyle())
            .disabled(!item.available)
            .opacity(item.available ? 1 : 0.45)
        }
    }

    private func words(_ item: SlashItem) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(item.label).type(.row).lineLimit(1)
            Text(item.available ? item.detail : item.reason ?? item.detail).type(.meta, Tone.muted).lineLimit(2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func icon(_ item: SlashItem) -> IconName {
        if item.isSkill { return .code }
        return switch item.id {
        case "plan": .list
        case "draft": .note
        case "btw": .chat
        case "compact": .layers
        case "folder": .folder
        default: .code
        }
    }

    /// Draft waits for the next message; the other modes live on the computer.
    private func isOn(_ item: SlashItem) -> Bool { item.id == "draft" ? chat.armed == "draft" : item.active }

    private func set(_ item: SlashItem, _ on: Bool) {
        if item.id == "draft" { chat.armed = on ? "draft" : nil; return }
        guard let composer = store.composer, let at = items?.firstIndex(where: { $0.id == item.id }) else { return }
        items?[at].active = on
        Task {
            do { _ = try await composer.run(item.id, enabled: on, text: nil, in: chat) } catch {
                items?[at].active = !on
                failed = error.localizedDescription
            }
        }
    }

    private func run(_ item: SlashItem) {
        if item.isSkill {
            chat.draft = "/\(item.id) " + chat.draft
            chat.wantsKeyboard = true
            return close()
        }
        if item.id == "btw" {
            chat.armed = "btw"
            chat.wantsKeyboard = true
            return close()
        }
        if item.id == "folder" {
            guard let session = store.sessions.first(where: { $0.id == chat.ref.id }) else { return close() }
            close()
            // One sheet goes before the next one comes.
            Task {
                try? await Task.sleep(for: .milliseconds(350))
                store.sessionSheet = .edit(session)
            }
            return
        }
        guard let composer = store.composer else { return }
        close()
        Task {
            do { store.toast = try await composer.run(item.id, enabled: nil, text: nil, in: chat) ?? "Sent to \(store.computer.name)" } catch { store.toast = error.localizedDescription }
        }
    }
}

/// How full the context is, and what to do about it (S33).
struct ContextSheet: View {
    let store: AppStore
    let chat: ChatStore
    let close: () -> Void
    @State private var working = false

    var body: some View {
        SheetScaffold(title: "Context", onDone: close) {
            if let context = chat.context {
                VStack(alignment: .leading, spacing: 0) {
                    let tint = context.ratio >= 0.8 ? Tone.warning : Tone.text
                    HStack(alignment: .firstTextBaseline) {
                        Text("\(context.percent)%").type(.number, tint)
                        Spacer()
                        Text("\(ContextUse.tokens(context.used)) of \(ContextUse.tokens(context.threshold)) tokens").type(.meta, Tone.muted)
                    }
                    GeometryReader { space in
                        Capsule().fill(Tone.raised).overlay(alignment: .leading) {
                            Capsule().fill(context.ratio >= 0.8 ? Tone.warning : Tone.accent).frame(width: space.size.width * context.ratio)
                        }
                    }
                    .frame(height: 8)
                    .padding(.top, 10)
                    .accessibilityHidden(true)
                    if let hint = context.hint { Text(hint).type(.labelRegular, Tone.soft).padding(.top, 16) }
                    RowGroup([0, 1], id: \.self) { row in
                        Button { row == 0 ? compact() : handoff() } label: {
                            ListRow(
                                icon: row == 0 ? .layers : .compose,
                                title: row == 0 ? "Compact now" : "New session with summary",
                                subtitle: row == 0 ? "Summarize older messages" : "Same model, starts from a brief"
                            )
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                    .disabled(!canSend || working || chat.isWorking)
                    .padding(.top, 18)
                    if let window = context.compactWindow {
                        Text("Auto-compact this session at").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, 18).padding(.bottom, 8)
                        Segmented(
                            options: [("standard", ContextUse.tokens(window == "standard" ? context.threshold : 400_000)), ("full", ContextUse.tokens(context.window))],
                            selected: window
                        ) { change($0) }
                        .disabled(!canSend)
                    }
                }
            }
        }
    }

    private var canSend: Bool { store.computer.status == .online && store.computer.canControl }

    private func compact() {
        guard let composer = store.composer else { return }
        close()
        Task {
            do { store.toast = try await composer.run("compact", enabled: nil, text: nil, in: chat) ?? "Compacting on \(store.computer.name)" } catch { store.toast = error.localizedDescription }
        }
    }

    private func handoff() {
        guard let composer = store.composer else { return }
        working = true
        Task {
            defer { working = false }
            do {
                let next = try await composer.handoff(chat)
                close()
                store.open(next)
            } catch {
                close()
                store.toast = error.localizedDescription
            }
        }
    }

    private func change(_ window: String) {
        guard let composer = store.composer, chat.context?.compactWindow != window else { return }
        Task { await chat.run { try await composer.configure(.compactWindow(window), in: chat) } }
    }
}

/// Model, effort, account and access (S34).
struct ModelSheet: View {
    let store: AppStore
    let chat: ChatStore
    let close: () -> Void

    var body: some View {
        SheetScaffold(title: "Model", onDone: close) {
            if let catalog = chat.catalog {
                VStack(alignment: .leading, spacing: 18) {
                    accounts(catalog)
                    models(catalog)
                    efforts(catalog)
                    options(catalog)
                    if catalog.usableAccounts.count > 1 { Text("Switching accounts opens a new chat.").type(.meta, Tone.muted).padding(.horizontal, 4) }
                }
                .disabled(!canSend)
            } else {
                HStack(spacing: 8) {
                    Spinner()
                    Text("Asking \(store.computer.name)…").type(.meta, Tone.muted)
                }
            }
        }
        .task {
            guard let composer = store.composer else { return }
            if chat.catalog == nil { try? await composer.loadCatalog(chat) }
            try? await composer.loadUsage(chat)
        }
    }

    private var canSend: Bool { store.computer.status == .online && store.computer.canControl }

    @ViewBuilder private func accounts(_ catalog: ModelCatalog) -> some View {
        if catalog.usableAccounts.count > 1 {
            VStack(alignment: .leading, spacing: 0) {
                SectionLabel(title: "Account")
                RowGroup(catalog.usableAccounts) { account in
                    let used = chat.usage[account.id]
                    Button { if account.id != catalog.account { change(.account(account.id)) } } label: {
                        ListRow(icon: .account, title: account.label, subtitle: used.map { "\($0.reset) · \($0.usedPercent)% used" }, trailing: .check(account.id == catalog.account))
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
        }
    }

    private func models(_ catalog: ModelCatalog) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionLabel(title: "Model")
            RowGroup(catalog.models.filter { $0.harness == catalog.harness }) { model in
                Button { if model.id != catalog.model { change(.model(id: model.id, harness: model.harness)) } } label: {
                    ListRow(icon: .sparkle, title: model.name, subtitle: model.note, trailing: .check(model.id == catalog.model))
                }
                .buttonStyle(RowButtonStyle())
            }
        }
    }

    @ViewBuilder private func efforts(_ catalog: ModelCatalog) -> some View {
        if let model = catalog.current, let key = model.effortKey, model.efforts.count > 1 {
            VStack(alignment: .leading, spacing: 8) {
                Text("Effort").type(.metaMedium, Tone.muted).padding(.horizontal, 4)
                Segmented(options: model.efforts.map { ($0.id, $0.label) }, selected: catalog.effort ?? "") { change(.setting(key: key, value: $0)) }
            }
        }
    }

    private func options(_ catalog: ModelCatalog) -> some View {
        VStack(spacing: 0) {
            if let key = catalog.current?.fastKey {
                Toggle(isOn: Binding(get: { catalog.fast }, set: { change(.setting(key: key, value: $0 ? "true" : "false")) })) {
                    HStack(spacing: 14) {
                        Icon(.bolt)
                        VStack(alignment: .leading, spacing: 1) {
                            Text("Fast mode").type(.row)
                            Text("Quicker replies, at a higher cost").type(.meta, Tone.muted)
                        }
                    }
                }
                .toggleStyle(PillToggleStyle())
                .padding(.horizontal, 16)
                .frame(minHeight: 66)
                Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset)
            }
            let hint = catalog.accessModes.first { $0.id == catalog.access }?.hint
            Menu {
                ForEach(catalog.accessModes) { mode in
                    Button { change(.access(mode.id)) } label: {
                        if mode.id == catalog.access { Label(mode.label, systemImage: "checkmark") } else { Text(mode.label) }
                    }
                }
            } label: {
                ListRow(icon: .shield, title: "Access", subtitle: hint, value: catalog.accessLabel)
            }
            .disabled(catalog.accessModes.isEmpty)
        }
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
    }

    private func change(_ change: SessionChange) {
        guard let composer = store.composer else { return }
        Task {
            do { try await composer.configure(change, in: chat) } catch { store.toast = error.localizedDescription }
        }
    }
}

/// Choices side by side on one capsule.
struct Segmented: View {
    let options: [(id: String, label: String)]
    let selected: String
    let choose: (String) -> Void

    var body: some View {
        HStack(spacing: 2) {
            ForEach(options, id: \.id) { option in
                Button { choose(option.id) } label: {
                    Text(option.label)
                        .type(.label, option.id == selected ? Tone.text : Tone.muted)
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                        .frame(maxWidth: .infinity, minHeight: 36)
                        .background(option.id == selected ? Tone.rail : .clear, in: Capsule())
                        .contentShape(Capsule())
                }
                .buttonStyle(PressableStyle())
                .accessibilityAddTraits(option.id == selected ? .isSelected : [])
            }
        }
        .padding(3)
        .background(Tone.surface, in: Capsule())
    }
}

/// Sending would start a stopped instance, which bills (S187).
struct WakeSheet: View {
    let request: WakeRequest
    let confirm: () -> Void
    let cancel: () -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                Icon(.cloud, size: 30)
                    .foregroundStyle(Tone.warning)
                    .frame(width: 64, height: 64)
                    .background(Tone.warningFill, in: Circle())
                    .padding(.top, 18)
                Text(resumes ? "Resume this session?" : "Send this message?").type(.title).accessibilityAddTraits(.isHeader).padding(.top, 16)
                Text("The instance is stopped. \(resumes ? "Resuming" : "Sending") wakes it, and it bills until it stops.")
                    .type(.body, Tone.soft).multilineTextAlignment(.center).padding(.top, 10)
                HStack(spacing: 12) {
                    Icon(.cloud)
                    Text(request.instance).type(.row).frame(maxWidth: .infinity, alignment: .leading)
                    if let price = request.price { Text(price).type(.labelRegular, Tone.muted) }
                }
                .padding(.horizontal, 16)
                .frame(minHeight: 54)
                .background(Tone.raised, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                .padding(.top, 20)
                Button(resumes ? "Resume and wake" : "Send and wake", action: confirm)
                    .buttonStyle(PillButtonStyle(height: 50))
                    .padding(.top, 16)
                Button("Cancel", action: cancel)
                    .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                    .padding(.top, 10)
            }
            .padding(.horizontal, Metric.margin)
            .padding(.bottom, 24)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    private var resumes: Bool { if case .resume = request.action { true } else { false } }
}
