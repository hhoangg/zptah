import SwiftUI

/// S73 and S209: the instances that exist and what each costs.
struct CloudInstancesScreen: View {
    let store: AppStore
    @State private var list: CloudList?
    @State private var failure: String?
    /// The computer was still reading when the app stopped asking.
    @State private var paused = false

    var body: some View {
        let state = store.cloud
        Page(title: "Cloud", subtitle: store.computer.name, action: (.refresh, "Refresh", { Task { await read() } })) {
            if let list, list.instances.isEmpty, !list.loading {
                EmptyState(icon: .cloud, iconColor: Tone.muted, title: "No cloud instances yet", message: "Start a session in the cloud to create one.", spacing: 10, width: 220)
                    .padding(.top, 27)
                WideButton(label: "New session", icon: .add, disabled: !store.canAnswerNow) { store.path.append(.sessions(.new)) }
                    .padding(.top, 20)
                if store.showsStateGallery { problems }
            } else if let list {
                VStack(spacing: 12) {
                    ForEach(list.instances) { card($0) }
                }
                if list.others > 0 { FootNote(list.others == 1 ? "1 other instance is not shown to this phone." : "\(list.others) other instances are not shown to this phone.").padding(.top, 12) }
                if paused {
                    Banner(icon: .pause, title: "Updates paused", subtitle: "The list no longer refreshes itself.", style: .warning, action: "Refresh")
                        .onTapGesture { Task { await read() } }.padding(.top, 12)
                } else if list.loading {
                    HStack(spacing: 8) { Spinner(size: 16); Text("Reading the instances").type(.meta, Tone.muted) }.padding(.top, 12)
                }
            } else if let failure {
                Banner(icon: .cloudOff, title: "Could not load the instances", subtitle: failure, style: .danger)
            } else {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            }
            if list?.instances.isEmpty == false || failure != nil {
                SettingsCard {
                    SettingsAction(icon: .settings, title: "Cloud settings") { store.path.append(.cloud(.settings)) }
                }
                .padding(.top, 12)
                FootNote("Delete an instance on your computer.").padding(.top, 12)
            }
        }
        .task(id: state.revision) { await read() }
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
        return VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top, spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(instance.name).type(.headline).lineLimit(1)
                    Text(kind + (instance.state == .stopped ? used.replacingOccurrences(of: "used", with: "last used") : used)).type(.meta, Tone.muted)
                }
                Spacer(minLength: 0)
                StatusPill(text: pill(instance).0, style: pill(instance).1)
            }
            if instance.state == .stopped {
                Text("Not billing now. Resume starts billing.").type(.labelRegular, Tone.soft).padding(.top, 12)
            } else if let price = instance.price {
                Text("\(price) (estimate)").type(.labelRegular, Tone.soft).padding(.top, 12)
            }
            if instance.state != .stopped {
                ForEach(instance.sessions) { session in
                    HStack(spacing: 8) {
                        Icon(.terminal, size: 16).foregroundStyle(Tone.muted)
                        Text(session.title + (session.busy ? " · Busy" : "")).type(.label).lineLimit(1)
                    }
                    .padding(.top, 12)
                }
            }
            if let action = action(instance) {
                Button(action.0, action: action.1)
                    .buttonStyle(PillButtonStyle(variant: .secondary, height: 44, fillsWidth: false))
                    .disabled(store.cloud.busy || !store.canAnswerNow)
                    .padding(.top, 12)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
    }

    private func pill(_ instance: CloudInstance) -> (String, StatusPill.Style) {
        if instance.stopRequested { return ("Stopping", .warning) }
        return switch instance.state {
        case .available: ("Available", .success)
        case .starting: ("Starting", .info)
        case .stopping: ("Stopping", .warning)
        case .stopped: ("Stopped", .neutral)
        case .unavailable: ("Unavailable", .danger)
        case .unknown: ("Not connected", .neutral)
        }
    }

    /// Each button opens a question or a page: nothing here starts or stops anything by itself.
    private func action(_ instance: CloudInstance) -> (String, () -> Void)? {
        switch instance.state {
        case .available where !instance.stopRequested: ("Stop", { store.cloud.sheet = .stop(instance) })
        case .stopped: instance.resumeSession.map { _ in ("Resume", { store.cloud.sheet = .resume(instance) }) }
        case .starting:
            instance.sessions.first.map { session in ("View steps", { store.open(ChatRef(.session, id: session.id, title: session.title)) }) }
        default: nil
        }
    }

    /// Reading bills nothing. While the computer is still looking, it is asked a few more times.
    private func read() async {
        guard let backend = store.cloudBackend else { return }
        paused = false
        for attempt in 0..<5 {
            do {
                let read = try await backend.cloudInstances()
                guard !Task.isCancelled else { return }
                list = read
                failure = nil
                if !read.loading { return }
            } catch {
                guard !Task.isCancelled else { return }
                failure = error.localizedDescription
                return
            }
            try? await Task.sleep(for: .seconds(2 + attempt))
            guard !Task.isCancelled else { return }
        }
        paused = true
    }
}
