import SwiftUI

extension View {
    /// The questions of the cloud. Each says what happens to the instance and to the bill before anything does.
    func cloudSheets(_ store: AppStore) -> some View {
        bottomSheet(item: Binding(get: { store.cloud.sheet }, set: { store.cloud.sheet = $0 }), height: CloudSheetView.height) {
            CloudSheetView(store: store, sheet: $0)
        }
    }
}

struct CloudSheetView: View {
    let store: AppStore
    let sheet: CloudSheet
    @State private var options: [NewSessionOptions.Cloud.Kind] = []
    @State private var kind: String?
    @State private var deleteToo = false
    @State private var loaded = false
    /// What a Stop question knows, and for which sheet: another one starts over.
    @State private var check: (sheet: String, value: StopCheck)?
    /// Goes up when the app comes back: what was read before may be old.
    @State private var returns = 0

    private var state: CloudPageState { store.cloud }
    private var name: String { store.computer.name }
    /// Closes this sheet only: an answer that comes late leaves a newer one alone.
    private func close() { if isShown { state.sheet = nil } }
    private var isShown: Bool { state.sheet?.id == sheet.id }

    static func height(_ sheet: CloudSheet) -> CGFloat {
        switch sheet {
        case .stop(let instance): instance.sessions.isEmpty ? 430 : 446 + 66 * CGFloat(min(instance.sessions.count, 4))
        case .stopSession: 578
        case .retry: 430
        case .resume(let instance): instance.price == nil ? 434 : 472
        case .move: 592
        case .moveBack: 592
        case .cancelMove: 442
        case .remove(let plan): min(760, (plan.live.isEmpty ? 440 : 560) + 66 * CGFloat(plan.lines.count))
        case .notice: 520
        }
    }

    var body: some View {
        switch sheet {
        case .stop(let instance):
            // The row it was opened with can be old: what the computer says now is shown.
            let found = state.list?.instances.first { $0.id == instance.id } ?? instance
            stopQuestion(title: "Stop \(instance.name)?", session: nil, id: instance.id, instance: found)
        case .stopSession(let session, let id):
            // Who shares the instance is read before anything is asked about it.
            let found = state.list?.instances.first { $0.id == id || $0.sessions.contains { $0.id == session } }
            stopQuestion(title: "Stop the instance?", session: session, id: found?.id ?? id, instance: found)
        case .retry(let session):
            confirm(.play, Tone.accent, Tone.accentFill, "Retry the start?", "It starts the instance, which bills while it runs.") {
                EmptyView()
            } buttons: {
                button("Retry and start billing", .primary) {
                    store.cloudChange { backend in
                        try await backend.retryStart(session: session)
                        close()
                        store.toast = "Retry requested"
                    }
                }
                button("Cancel", .secondary, action: close)
            }
        case .resume(let instance):
            confirm(.play, Tone.accent, Tone.accentFill, "Resume \(instance.name)?", "A running instance is billable until it stops.") {
                if let price = instance.price { facts { ListRow(icon: .card, title: "Cost", value: price, trailing: .none) } }
            } buttons: {
                button("Resume and start billing", .primary) {
                    guard let session = instance.resumeSession else { return }
                    store.cloudChange { backend in
                        try await store.asked(.resume, instance.id) { try await backend.resume(session: session.id); return nil }
                        close()
                        store.toast = "Resume requested"
                    }
                }
                button("Cancel", .secondary, action: close)
            }
        case .move(let session, let project, _):
            let chosen = options.first { $0.id == kind } ?? options.first
            confirm(.cloud, Tone.accent, Tone.accentFill, "Move this session to the cloud?",
                    "The code and the conversation are copied to a new instance. The session keeps working when your computer sleeps.") {
                facts {
                    Menu {
                        ForEach(options, id: \.id) { option in Button(CloudTarget.name(option.id)) { kind = option.id } }
                    } label: {
                        ListRow(icon: .cloud, title: "Runs on", value: chosen.map { CloudTarget.name($0.id) } ?? "\(name) decides")
                    }
                    .buttonStyle(RowButtonStyle())
                    RowDivider()
                    ListRow(icon: .card, title: "Cost", value: chosen?.price?.replacingOccurrences(of: "/hour", with: " per hour") ?? "Billed by the provider", trailing: .none)
                    RowDivider()
                    ListRow(icon: .computer, title: "Instance", value: "New", trailing: .none)
                }
                FootNote(loaded && options.isEmpty ? "Moving is not available for this session now. Check the cloud setup on \(name)."
                         : "It bills while it runs. You can move it back later.").padding(.top, 10)
            } buttons: {
                // Without a known place to run, nothing billable is asked for.
                button("Move and start billing", .primary, disabled: chosen == nil) {
                    let target = chosen?.id
                    store.cloudChange { backend in
                        try await backend.moveToCloud(session: session, kind: target)
                        guard isShown else { return }
                        close()
                        store.open(ChatRef(.session, id: session, title: store.sessions.first { $0.id == session }?.title ?? "Session"))
                    }
                }
                button("Cancel", .secondary, action: close)
            }
            .task {
                let found = try? await store.sessionsBackend?.newSessionOptions(projectId: project)
                options = found?.cloud?.kinds.filter(\.ready) ?? []
                loaded = true
            }
        case .moveBack(let session):
            confirm(.computer, Tone.accent, Tone.accentFill, "Continue on \(name)?", "The chat and the code come back from the cloud and the work goes on there.") {
                facts {
                    ListRow(icon: .cloud, title: "May wake the instance", subtitle: "It bills while the work is copied", trailing: .none)
                    RowDivider()
                    ListRow(icon: .laptop, title: "Confirm on the computer", subtitle: "\(name) asks before it starts", trailing: .none)
                }
            } buttons: {
                button("Continue on \(name)", .primary) {
                    store.cloudChange { backend in
                        try await backend.moveToLocal(session: session)
                        guard isShown else { return }
                        close()
                        store.open(ChatRef(.session, id: session, title: store.sessions.first { $0.id == session }?.title ?? "Session"))
                    }
                }
                button("Cancel", .secondary, action: close)
            }
        case .cancelMove(let session):
            confirm(.cloudOff, Tone.warning, Tone.warningFill, "Cancel this move?", "The session and its workspace are kept as they are. Nothing is deleted.") {
                EmptyView()
            } buttons: {
                button("Cancel move", .destructive) { store.cloudChange { try await $0.cancelMove(session: session); close() } }
                button("Keep moving", .secondary, action: close)
            }
        case .remove(let plan):
            let count = plan.projects.count
            // The computer's own words for everything the removal does; an older one that sends none gets these.
            let message = !plan.lines.isEmpty ? plan.lines.map(HiddenText.name).joined(separator: "\n\n")
                : count == 0 ? "No project uses it."
                : "\(count) \(count == 1 ? "project goes" : "projects go") back to no Docker account: \(plan.projects.formatted(.list(type: .and)))."
            confirm(.cloudOff, Tone.danger, Tone.dangerFill, "Remove \(plan.name)?", message, alignment: plan.lines.isEmpty ? .center : .leading) {
                if !plan.live.isEmpty {
                    let many = plan.live.count > 1
                    facts {
                        ListRow(icon: .warning, title: many ? "\(plan.live.count) sandboxes still exist" : "1 sandbox still exists",
                                subtitle: many ? "They bill and zptah cannot manage them" : "It bills and zptah cannot manage it", iconColor: Tone.warning, trailing: .none)
                        RowDivider()
                        SwitchRow(icon: .trash, title: many ? "Delete those sandboxes too" : "Delete that sandbox too", subtitle: "It cannot be undone", isOn: $deleteToo)
                    }
                }
                if plan.lines.isEmpty, let warning = plan.warning { FootNote(warning).padding(.top, 10) }
            } buttons: {
                button("Remove account", .destructive) {
                    let delete = deleteToo
                    store.cloudChange { backend in
                        if let changed = try await backend.remove(plan, deleteSandboxes: delete) {
                            guard isShown else { return }
                            // Nothing was removed: what it touches is asked about again, with deleting off.
                            state.sheet = .remove(changed)
                            store.toast = "It changed. Check again."
                        } else {
                            close()
                            store.toast = "Account removed"
                        }
                    }
                }
                button("Keep it", .secondary, action: close)
            }
            .id(plan.id)
        case .notice(let notice):
            confirm(.info, Tone.accent, Tone.accentFill, "Copy your Claude setup?", notice) {
                EmptyView()
            } buttons: {
                button("Copy it to new instances", .primary) {
                    store.cloudChange { _ = try await $0.change(.copySetup(true, acknowledge: true)); close() }
                }
                button("Cancel", .secondary, action: close)
            }
        }
    }

    /// `session` is set when the chat asked; `instance` is missing when it could not be read.
    private func stopQuestion(title: String, session: String?, id: String?, instance: CloudInstance?) -> some View {
        let known = check?.sheet == sheet.id ? check?.value ?? .checking() : .checking()
        let checking = if case .checking = known { true } else { false }
        // Nothing read before is shown as if it were true now.
        let sessions = checking ? [] : instance?.sessions ?? []
        let shared = sessions.count > 1 ? "\(sessions.count) sessions share this instance. " : ""
        return confirm(.stop, Tone.warning, Tone.warningFill, title, "\(shared)Billing stops once it has stopped. Files stay, and sending a message wakes it again.") {
            switch known {
            case .checking(let failure):
                if let failure {
                    Banner(icon: .warning, title: "Could not check who shares it", subtitle: failure, style: .warning).padding(.top, 20)
                }
                HStack(spacing: 8) { Spinner(size: 16); Text("Checking who shares it").type(.meta, Tone.muted) }.padding(.top, 20)
            case .unchecked(let failure):
                Banner(icon: .warning, title: "Could not check who shares it", subtitle: [failure, "Other sessions may be working on it and be interrupted."].compactMap { $0 }.joined(separator: " "), style: .warning)
                    .padding(.top, 20)
            case .fresh:
                if session != nil, instance == nil {
                    Banner(icon: .warning, title: "Could not check who shares it", subtitle: "Other sessions may be working on it and be interrupted.", style: .warning)
                        .padding(.top, 20)
                }
            }
            if !sessions.isEmpty {
                facts {
                    ForEach(sessions) { session in
                        if session.id != sessions.first?.id { RowDivider() }
                        ListRow(icon: .terminal, title: session.title, subtitle: session.busy ? "Busy, it will be interrupted" : known == .fresh ? "Not working now" : "Not known if it is working", trailing: .none)
                    }
                }
            }
        } buttons: {
            button("Stop instance", .destructive, disabled: checking) {
                store.cloudChange { backend in
                    let warning = try await store.asked(.stop, id) {
                        if let instance { try await backend.stop(instance: instance) } else { try await backend.stop(session: session ?? "") }
                    }
                    close()
                    store.toast = warning ?? "Stop requested"
                }
            }
            button("Keep it running", .secondary, action: close)
        }
        .task(id: "\(sheet.id) \(returns)") {
            let asked = sheet.id
            check = (asked, .checking())
            await store.checkBeforeStop { check = (asked, $0) }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in returns += 1 }
    }

    private func facts<Rows: View>(@ViewBuilder _ rows: () -> Rows) -> some View {
        VStack(spacing: 0) { rows() }.modifier(Grouped(fill: Tone.raised)).padding(.top, 20)
    }

    private func confirm<Extra: View, Buttons: View>(_ icon: IconName, _ color: Color, _ fill: Color, _ title: String, _ message: String, alignment: TextAlignment = .center,
                                                     @ViewBuilder extra: () -> Extra, @ViewBuilder buttons: () -> Buttons) -> some View {
        ConfirmSheet(icon: icon, color: color, fill: fill, title: title, message: message, messageAlignment: alignment, extra: extra, buttons: buttons)
    }

    private func button(_ label: String, _ variant: PillButtonStyle.Variant, disabled: Bool = false, action: @escaping () -> Void) -> some View {
        WideButton(label: label, variant: variant, disabled: state.busy || disabled, action: action)
    }
}
