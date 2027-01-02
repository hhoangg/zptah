import SwiftUI

/// The steps of a start or a move.
struct CloudStepList: View {
    let steps: [CloudStep]

    var body: some View {
        VStack(spacing: 0) {
            ForEach(steps) { step in
                if step.id != steps.first?.id { RowDivider() }
                HStack(spacing: 14) {
                    Group {
                        switch step.status {
                        case .done: Icon(.success, size: 20).foregroundStyle(Tone.success)
                        case .running: Spinner(size: 20).foregroundStyle(Tone.accent)
                        case .failed: Icon(.cancelCircle, size: 20).foregroundStyle(Tone.danger)
                        case .attention: Icon(.alert, size: 20).foregroundStyle(Tone.warning)
                        case .waiting: Icon(.circle, size: 20).foregroundStyle(Tone.muted)
                        }
                    }
                    VStack(alignment: .leading, spacing: 0) {
                        Text(step.title).type(.row, step.status == .waiting ? Tone.muted : Tone.text).lineLimit(2)
                        if let note = step.note { Text(note).type(.caption, Tone.muted) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    if let time = step.time { Text(time).type(.caption, Tone.muted) }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 6)
                .frame(minHeight: 52)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel([step.title, spoken(step.status), step.note, step.time].compactMap { $0 }.joined(separator: ", "))
            }
        }
        .modifier(Grouped())
    }

    private func spoken(_ status: CloudStep.Status) -> String {
        switch status {
        case .done: "done"
        case .running: "running"
        case .failed: "failed"
        case .attention: "needs you"
        case .waiting: "not started"
        }
    }
}

/// What the instance of a chat is doing, under its messages (S74, S178-S189).
struct CloudChatCards: View {
    let store: AppStore
    let chat: ChatStore

    private var computer: String { store.computer.name }
    private var session: String { chat.ref.id }
    private var acts: Bool { store.canAnswerNow && !store.cloud.busy && store.cloudBackend != nil }

    private var control: Bool { store.computer.canControl }
    private var moves: Bool { store.cloudBackend?.canMoveSessions == true }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let back = chat.moveBack {
                moveBack(back)
            } else if chat.moveAsked {
                moveAsked
            } else if let cloud = chat.cloud {
                asked(cloud)
                if cloud.startFailed {
                    startFailed(cloud)
                } else if cloud.starting {
                    starting(cloud)
                } else if cloud.moving {
                    moving(cloud)
                } else {
                    running(cloud)
                }
            }
            if store.showsStateGallery { gallery }
        }
        .onChange(of: chat.cloud?.state, initial: true) { _, state in
            guard let state else { return }
            if state == .available { chat.wakeSent = false }
            if let id = store.cloudID(of: chat) { store.cloud.observe(id, state) }
        }
        // What was asked is read again until the computer reports it, as on the list.
        .task(id: store.cloud.revision) {
            if action != nil { await store.followCloud(page: false) }
        }
    }

    private var action: CloudAction? { store.cloudID(of: chat).flatMap { store.cloud.actions[$0] } }
    private var report: StopReport? {
        store.cloudID(of: chat).flatMap { id in store.cloud.list?.instances.first { $0.id == id } }?.stopReport
    }

    /// What this phone asked of the instance and the computer has not reported.
    @ViewBuilder private func asked(_ cloud: SessionCloud) -> some View {
        let _ = store.cloud.reads
        if let action, !action.answered(by: cloud.state) {
            let stops = action.kind == .stop
            if store.cloudUnknown(action) {
                Banner(icon: .warning, title: "Not known whether it \(stops ? "stopped" : "started")", subtitle: "Check again.", style: .warning,
                       action: "Check again", run: { if let id = store.cloudID(of: chat) { Task { await store.checkCloudAgain(id) } } })
            } else if stops {
                Banner(icon: .stop, title: report?.text ?? "Stop requested", subtitle: "Waiting for \(computer) to report it. It may still bill.", style: .info,
                       action: report == .stillRunning && control ? "Stop" : nil, run: acts ? { stop() } : nil)
            } else if cloud.state == .stopped {
                Banner(icon: .play, title: "Resume requested", subtitle: "Waiting for \(computer) to report it. It may already bill.", style: .info)
            }
            if let warning = action.warning { Text(warning).type(.meta, Tone.muted) }
        }
    }

    @ViewBuilder private func starting(_ cloud: SessionCloud) -> some View {
        if action?.kind != .stop {
            Banner(icon: .cloud, title: "Starting the instance", subtitle: [cloud.eta.map { "\($0)." }, "It bills now."].compactMap { $0 }.joined(separator: " "),
                   style: .info, action: control ? "Stop" : nil, run: acts ? { stop() } : nil)
        }
        CloudStepList(steps: cloud.startup)
    }

    @ViewBuilder private func startFailed(_ cloud: SessionCloud) -> some View {
        Banner(icon: .warning, title: "Startup failed", subtitle: cloud.startupError ?? "", style: .danger)
        CloudStepList(steps: cloud.startup)
        if cloud.kept {
            Banner(icon: .cloud, title: "The instance was kept", subtitle: "It bills until you stop it.", style: .warning)
        }
        if control {
            WideButton(label: "Retry the start", icon: .refresh, disabled: !acts) { store.cloud.sheet = .retry(session: session) }
            FootNote("A retry starts the instance, which bills while it runs.")
        }
        if cloud.kept && control && action?.kind != .stop {
            WideButton(label: "Stop instance", variant: .destructive, disabled: !acts) { stop() }
        }
    }

    @ViewBuilder private func moving(_ cloud: SessionCloud) -> some View {
        if cloud.moveFailed {
            Banner(icon: .warning, title: "The move failed", subtitle: "The session is still on \(computer).", style: .danger)
            CloudStepList(steps: cloud.move)
            if moves {
              HStack(spacing: 9) {
                Button("Cancel move") { store.cloud.sheet = .cancelMove(session: session) }.buttonStyle(PillButtonStyle(variant: .secondary))
                // Back through the sheet, which says what it costs.
                Button("Move again") { moveAgain() }.buttonStyle(PillButtonStyle())
            }
            .disabled(!acts)
            }
        } else {
            Banner(icon: .cloud, title: "Moving to the cloud", subtitle: "Step \(cloud.moveStep) of \(cloud.move.count). \(cloud.moveStep > 2 ? "Billing has started." : "It bills once the instance starts.")", style: .info)
            CloudStepList(steps: cloud.move)
            if moves { WideButton(label: "Cancel move", variant: .secondary, disabled: !acts) { store.cloud.sheet = .cancelMove(session: session) } }
        }
    }

    @ViewBuilder private func running(_ cloud: SessionCloud) -> some View {
        if let stops = cloud.stopsAt, cloud.state == .available, action == nil {
            Banner(icon: .timer, title: "It stops at \(stops.formatted(date: .omitted, time: .shortened))", subtitle: "Nothing has used it for a while.", style: .warning,
                   action: control ? "Keep" : nil, run: acts ? { store.cloudChange { try await $0.keepRunning(session: session) } } : nil)
            if control { Text("Keeping it running keeps billing until it stops.").type(.meta, Tone.muted) }
        }
        // A request says it instead of the state the computer reported before it.
        if cloud.state != .available, action == nil {
            let stops = CloudInstance.canStop(cloud.state, report: report) && control
            CloudStateBar(state: cloud.state, computer: computer, sent: chat.wakeSent, stop: stops && acts ? { stop() } : nil)
        }
    }

    @ViewBuilder private func moveBack(_ back: MoveBack) -> some View {
        switch back.phase {
        case .waiting:
            Banner(icon: .laptop, title: "Confirm on \(computer)", subtitle: "A window is open there.", style: .warning)
            if !back.steps.isEmpty { CloudStepList(steps: back.steps) }
            if store.cloudBackend?.canWithdrawMove == true {
                WideButton(label: "Stop asking", variant: .secondary) { chat.moveBack = nil }
            } else {
                WideButton(label: "Hide this", variant: .secondary) { forgetMove() }
                FootNote("\(computer) may still be asking. Answer or close it there.")
            }
        case .moving:
            Banner(icon: .spinner, title: "Moving back to \(computer)", subtitle: "The instance bills until this is done.", style: .info)
            CloudStepList(steps: back.steps)
            FootNote("You can close zptah. The move goes on without the phone.")
        case .done:
            Banner(icon: .success, title: "Back on \(computer)", subtitle: "The code is in a new worktree.", style: .success)
            VStack(spacing: 0) {
                if let branch = back.branch { ListRow(icon: .code, title: "Changes", subtitle: branch, value: back.changes, trailing: .none) }
                if back.instanceDeleted {
                    RowDivider()
                    ListRow(icon: .cloudOff, title: chat.cloudInstance ?? "Cloud instance", subtitle: "Deleted, no other session used it", trailing: .none)
                }
            }
            .modifier(Grouped())
            if store.showsStateGallery {
                SectionLabel(title: "When the instance stays").padding(.top, 8)
                Banner(icon: .cloud, title: "The sandbox was kept", subtitle: "It has work that is not here yet.", style: .warning, action: "Open")
            }
        case .failed:
            Banner(icon: .warning, title: "Could not move back", subtitle: "The chat is still in the cloud.", style: .danger)
            CloudStepList(steps: back.steps)
            Text("Nothing was lost. If files on \(computer) were changed, restore the backup there.").type(.labelRegular, Tone.muted)
            WideButton(label: "Try again", icon: .refresh, disabled: !acts) { store.cloud.sheet = .moveBack(session: session) }
            WideButton(label: "Stay in the cloud", variant: .secondary) { chat.moveBack = nil }
        }
    }

    /// The computer sends no steps while a session is still on it, so only what is known is said.
    @ViewBuilder private var moveAsked: some View {
        Banner(icon: .cloud, title: "Move to the cloud asked", subtitle: "\(computer) sends no progress to phones. Follow it there. It bills once the instance starts.", style: .info)
        if moves { WideButton(label: "Cancel move", variant: .secondary, disabled: !acts) { store.cloud.sheet = .cancelMove(session: session) } }
        WideButton(label: "Hide this", variant: .secondary) { forgetMove() }
    }

    private func forgetMove() {
        store.cloudBackend?.forgetMove(session: session)
        chat.moveBack = nil
        chat.moveAsked = false
    }

    private func moveAgain() {
        let listed = store.sessions.first { $0.id == session }
        store.cloud.sheet = .move(session: session, project: listed?.projectId ?? "", title: chat.ref.title)
    }

    /// The sheet says what stopping does before anything is stopped.
    private func stop() {
        store.cloud.sheet = .stopSession(session, instance: store.cloudID(of: chat))
    }

    /// The design's side by side states, in the sample app only.
    @ViewBuilder private var gallery: some View {
        if let gallery = chat.cloudGallery {
            switch gallery {
            case .bars:
                Text("What the bar above the message box can say").type(.meta, Tone.muted)
                ForEach([CloudState.stopped, .stopping, .starting, .unavailable, .unknown], id: \.self) { CloudStateBar(state: $0, computer: computer) }
            case .refusals:
                SectionLabel(title: "Before it can start")
                ForEach(MoveRefusal.allCases, id: \.self) { $0.banner(computer) }
            case .stopRequested:
                SectionLabel(title: "After you stop it")
                Banner(icon: .stop, title: "Stop requested", subtitle: "Waiting for \(computer) to report it. It may still bill.", style: .info)
            }
        }
    }
}

/// S186: the line above the message box of a chat whose instance is not running.
struct CloudStateBar: View {
    let state: CloudState
    let computer: String
    /// A message went along with the start.
    var sent = false
    var stop: (() -> Void)?

    var body: some View {
        switch state {
        case .stopped: Banner(icon: .cloudOff, title: "Stopped", subtitle: "Sending wakes it, then it bills again.", style: .warning)
        case .stopping: Banner(icon: .hourglass, title: "Stopping", subtitle: "Sending wakes it again when it stops.", style: .warning, action: stop == nil ? nil : "Stop", run: stop)
        case .starting:
            Banner(icon: .spinner, title: sent ? "Waking" : "Starting", subtitle: sent ? "Your message sends when it is ready." : "You can send when it is ready.",
                   style: .info, action: stop == nil ? nil : "Stop", run: stop)
        case .unavailable: Banner(icon: .warning, title: "Unavailable", subtitle: "Sending is off until it is back.", style: .danger, action: stop == nil ? nil : "Stop", run: stop)
        case .unknown: Banner(icon: .wifiOff, title: "Not connected", subtitle: "\(computer) cannot reach it now.", style: .danger)
        case .available: EmptyView()
        }
    }
}

extension MoveRefusal {
    func banner(_ computer: String) -> Banner {
        switch self {
        case .turnRunning: Banner(icon: .spinner, title: "A turn is running", subtitle: "Wait for it to finish.", style: .warning)
        case .otherMove: Banner(icon: .computer, title: "Another move is open", subtitle: "Try again when it finishes.", style: .warning)
        case .busy: Banner(icon: .cloud, title: "This workspace is busy", subtitle: "It is being stopped or deleted.", style: .warning)
        case .off: Banner(icon: .lock, title: "Moves are off on \(computer)", subtitle: "Turn on cloud start and Git push there.", style: .warning)
        }
    }
}
