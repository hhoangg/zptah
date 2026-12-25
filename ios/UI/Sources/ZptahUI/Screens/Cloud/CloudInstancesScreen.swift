import SwiftUI

/// S73 and S209: the instances that exist and what each costs.
struct CloudInstancesScreen: View {
    let store: AppStore

    var body: some View {
        let state = store.cloud
        let list = state.list
        Page(title: "Cloud", subtitle: store.computer.name, action: (.refresh, "Refresh", { state.revision += 1 })) {
            if let list, list.instances.isEmpty, !list.loading {
                EmptyState(icon: .cloud, iconColor: Tone.muted, title: "No cloud instances yet", message: "Start a session in the cloud to create one.", spacing: 10, width: 220)
                    .padding(.top, 27)
                WideButton(label: "New session", icon: .add, disabled: !store.canAnswerNow) { store.path.append(.sessions(.new)) }
                    .padding(.top, 20)
                if store.showsStateGallery { problems }
            } else if let list {
                if state.listFailure != nil {
                    Banner(icon: .cloudOff, title: "Could not refresh the list", subtitle: "This is the last result.", style: .danger).padding(.bottom, 12)
                }
                VStack(spacing: 12) {
                    ForEach(list.instances) { card($0) }
                }
                if list.others > 0 { FootNote(list.others == 1 ? "1 other instance is not shown to this phone." : "\(list.others) other instances are not shown to this phone.").padding(.top, 12) }
                if state.paused {
                    Banner(icon: .pause, title: "Updates paused", subtitle: "The list no longer refreshes itself.", style: .warning, action: "Refresh")
                        .onTapGesture { state.revision += 1 }.padding(.top, 12)
                } else if list.loading {
                    HStack(spacing: 8) { Spinner(size: 16); Text("Reading the instances").type(.meta, Tone.muted) }.padding(.top, 12)
                }
            } else if let failure = state.listFailure {
                Banner(icon: .cloudOff, title: "Could not load the instances", subtitle: failure, style: .danger)
            } else {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            }
            if list?.instances.isEmpty == false || state.listFailure != nil {
                SettingsCard {
                    SettingsAction(icon: .settings, title: "Cloud settings") { store.path.append(.cloud(.settings)) }
                }
                .padding(.top, 12)
                FootNote("Delete an instance on your computer.").padding(.top, 12)
            }
        }
        .task(id: state.revision) { await store.followCloud() }
        // What was read before the app went to the back may be old.
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in state.revision += 1 }
    }

    @ViewBuilder private var problems: some View {
        SectionLabel(title: "When the list has a problem").padding(.top, 20)
        Banner(icon: .cloudOff, title: "Could not load the instances", subtitle: "Try again.", style: .danger)
        Banner(icon: .pause, title: "Updates paused", subtitle: "The list no longer refreshes itself.", style: .warning, action: "Refresh")
            .padding(.top, 12)
    }

    private func card(_ instance: CloudInstance) -> some View {
        let kind = CloudTarget.name(instance.kind)
        let used = instance.lastUsedAt.map { " · used \(Format.ago($0, now: store.clock()).replacingOccurrences(of: "just now", with: "now"))" } ?? ""
        let row = CloudRow(instance, store.cloud.actions[instance.id], unknown: store.cloud.actions[instance.id].map(store.cloudUnknown) ?? false, computer: store.computer.name)
        // `reads` makes the card look at the clock again after each read.
        _ = store.cloud.reads
        return VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(instance.name).type(.headline).lineLimit(1)
                    Text(kind + (instance.state == .stopped ? used.replacingOccurrences(of: "used", with: "last used") : used)).type(.meta, Tone.muted)
                }
                Spacer(minLength: 0)
                StatusPill(text: row.pill, style: row.style)
            }
            ForEach(row.notes, id: \.self) { Text($0).type(.labelRegular, Tone.soft).padding(.top, 12) }
            if !row.atRest, let price = instance.price {
                Text("\(price) (estimate)").type(.labelRegular, Tone.soft).padding(.top, 12)
            }
            if !row.atRest {
                ForEach(instance.sessions) { session in
                    HStack(spacing: 8) {
                        Icon(.terminal, size: 16).foregroundStyle(Tone.muted)
                        Text(session.title + (session.busy ? " · Busy" : "")).type(.label).lineLimit(1)
                    }
                    .padding(.top, 12)
                }
            }
            if !row.buttons.isEmpty {
                HStack(spacing: 9) {
                    ForEach(row.buttons, id: \.self) { button in
                        Button(button.rawValue) { tap(button, instance) }
                            .buttonStyle(PillButtonStyle(variant: .secondary, height: 44, fillsWidth: false))
                            .disabled(store.cloud.busy || (button != .checkAgain && !store.canAnswerNow))
                    }
                }
                .padding(.top, 12)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
    }

    /// Each button opens a question or a page: nothing here starts or stops anything by itself.
    private func tap(_ button: CloudRow.Button, _ instance: CloudInstance) {
        switch button {
        case .stop: store.cloud.sheet = .stop(instance)
        case .resume: store.cloud.sheet = .resume(instance)
        case .checkAgain: Task { await store.checkCloudAgain(instance.id) }
        case .steps:
            if let session = instance.sessions.first { store.open(ChatRef(.session, id: session.id, title: session.title)) }
        }
    }
}

/// What one instance's card says and offers: the computer's state and report, and what this phone asked and has not
/// seen happen. Nothing is called stopped or not billing on the strength of a request.
struct CloudRow: Equatable {
    enum Button: String, Hashable {
        case stop = "Stop", resume = "Resume", checkAgain = "Check again", steps = "View steps"
    }

    var pill: String
    var style: StatusPill.Style
    var notes: [String] = []
    var buttons: [Button] = []
    /// Reported stopped, with nothing asked since: no price and no sessions.
    var atRest: Bool

    init(_ instance: CloudInstance, _ action: CloudAction?, unknown: Bool, computer: String) {
        let waiting = action != nil && !unknown
        let report = instance.stopReport
        atRest = instance.state == .stopped && action == nil && report == nil
        (pill, style) = switch instance.state {
        case .available: ("Available", .success)
        case .starting: ("Starting", .info)
        case .stopping: ("Stopping", .warning)
        case .stopped: ("Stopped", .neutral)
        case .unavailable: ("Unavailable", .danger)
        case .unknown: ("Not connected", .neutral)
        }
        if let report { (pill, style) = (report == .stillRunning ? "Still running" : "Stopping", .warning) }
        if let action, report == nil {
            (pill, style) = unknown ? ("Not known", .warning) : action.kind == .stop ? ("Stop requested", .warning) : ("Resume requested", .info)
        }
        if let report { notes.append(report.text) }
        if let action {
            let stops = action.kind == .stop
            if unknown {
                notes.append("Not known whether it \(stops ? "stopped" : "started"). Check again.")
            } else if report == nil {
                notes.append("Waiting for \(computer) to report it. It may \(stops ? "still" : "already") bill.")
            }
            if let warning = action.warning { notes.append(warning) }
        }
        if atRest { notes.append("Not billing now. Resume starts billing.") }
        // The row waits for the computer, so a second tap sends no second request. A stop that did not work is the
        // computer's answer: it can be asked again at once.
        let locked = waiting && report != .stillRunning
        if unknown { buttons.append(.checkAgain) }
        if !locked, instance.canStop { buttons.append(.stop) }
        if !locked, instance.state == .stopped, report == nil, !instance.sessions.isEmpty { buttons.append(.resume) }
        if instance.state == .starting, !instance.sessions.isEmpty { buttons.append(.steps) }
    }
}
