import SwiftUI

/// S42 and S43: what a Mono did and what it keeps.
struct MonoDetailsScreen: View {
    let store: AppStore
    let mono: String
    @State private var details: MonoDetails?
    @State private var allDocuments = false
    /// The action just run, or why it did not run.
    @State private var ran: Ran?

    private enum Ran: Equatable { case sent(String), busy, failed(String) }

    var body: some View {
        let summary = store.mono(mono)
        let name = summary?.name ?? "Mono"
        ScrollViewReader { proxy in
            Page(title: name, subtitle: subtitle, action: store.canAnswerNow && summary != nil ? (.edit, "Edit", { store.path.append(.monos(.edit(mono: mono))) }) : nil) {
                if let summary {
                    Loading(store: store, load: { try await $0.details(of: mono) }, value: $details) { details in
                        content(summary, details)
                            .onAppear {
                                guard let anchor = store.monoAnchor else { return }
                                Task { try? await Task.sleep(for: .milliseconds(100)); proxy.scrollTo(anchor, anchor: .top) }
                            }
                    }
                } else {
                    MonoBanner(kind: .unavailable)
                }
            }
        }
    }

    private var subtitle: String? {
        guard let details else { return store.computer.name }
        let state = details.needsYou ? "Needs you" : details.working ? "Working" : store.computer.status == .online ? "Online" : "Saved"
        return [state, details.model].compactMap { $0 }.joined(separator: " · ")
    }

    private func content(_ summary: MonoSummary, _ details: MonoDetails) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 16) {
                PixelMono(summary.look, size: 64)
                VStack(alignment: .leading, spacing: 2) {
                    Text(summary.name).type(.title)
                    if !details.about.isEmpty { Text(details.about).type(.meta, Tone.muted) }
                }
            }
            .accessibilityElement(children: .combine)
            if !details.stats.isEmpty {
                HStack(spacing: 12) {
                    ForEach(details.stats, id: \.label) { stat in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(stat.value).type(.title).lineLimit(1).minimumScaleFactor(0.6)
                            Text(stat.label).type(.caption, Tone.muted).lineLimit(1).minimumScaleFactor(0.8)
                        }
                        .padding(.horizontal, 14)
                        .frame(maxWidth: .infinity, minHeight: 68, alignment: .leading)
                        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
                        .accessibilityElement(children: .combine)
                    }
                }
                .padding(.top, 16)
            }
            Card {
                link("Mono tasks", details.openTasks.map { "\($0) open" }, .task, .tasks(mono: mono),
                     pill: details.tasksNeedingYou > 0 ? ("\(details.tasksNeedingYou) need you", .warning) : nil)
                RowDivider()
                link("Action log", "What it changed and who approved it", .list, .log(mono: mono))
                if let note = details.sessionsNote {
                    RowDivider()
                    link("Sessions it started", note, .terminal, .sessions(mono: mono))
                }
            }
            .padding(.top, 16)
            if let ran { banner(ran).padding(.top, 14) }
            if !details.actions.isEmpty {
                SectionLabel(title: "Actions").padding(.top, 18)
                RowGroup(details.actions) { action in
                    if store.canAnswerNow {
                        Button { run(action) } label: { ListRow(icon: .play, title: action.name, subtitle: action.note, value: "Run", valueColor: Tone.accent, trailing: .none) }
                            .buttonStyle(RowButtonStyle())
                    } else {
                        ListRow(icon: .play, title: action.name, subtitle: action.note, trailing: .none)
                    }
                }
            }
            if !details.contributions.isEmpty {
                SectionLabel(title: "Contributions, last 6 months", link: details.streak > 0 ? "\(details.streak)-day streak" : nil).padding(.top, 18)
                Contributions(levels: details.contributions)
            }
            habits(details)
            documents(details)
            mind(details)
            if store.monosBackend?.offersReset == true, store.canAnswerNow {
                Card {
                    Button { store.monoSheet = .reset(summary) } label: { ListRow(icon: .trash, title: "Reset conversation", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                        .buttonStyle(RowButtonStyle())
                }
                .padding(.top, 18)
            }
            if store.showsStateGallery { Color.clear.frame(height: 400) }
        }
    }

    @ViewBuilder private func habits(_ details: MonoDetails) -> some View {
        if !details.habits.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                SectionLabel(title: "Habits")
                RowGroup(details.habits) { habit in
                    Button { store.path.append(.monos(.habit(mono: mono, habit: habit.id))) } label: {
                        ListRow(icon: habit.paused ? .pause : habit.running ? .spinner : habit.subtitle.hasPrefix("Every ") && habit.subtitle.contains("minute") ? .refresh : .calendar,
                                title: habit.name, subtitle: habit.subtitle, value: habit.value)
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
            .padding(.top, 18)
            .id("habits")
        }
    }

    @ViewBuilder private func documents(_ details: MonoDetails) -> some View {
        if !details.documents.isEmpty {
            SectionLabel(title: "Documents", link: details.documents.count > 2 && !allDocuments ? "See all" : nil) { allDocuments = true }.padding(.top, 18)
            RowGroup(allDocuments ? details.documents : Array(details.documents.prefix(2))) { document in
                Button {
                    let chat = ChatRef(.mono, id: mono, title: store.mono(mono)?.name ?? "Mono")
                    store.path.append(.transcript(.document(DocumentRef(chat: chat, documentId: document.id, title: document.title, byline: "Made by \(chat.title)"))))
                } label: {
                    ListRow(icon: document.isVisual ? .chart : .note, title: document.title, subtitle: document.note)
                }
                .buttonStyle(RowButtonStyle())
            }
        }
    }

    private func mind(_ details: MonoDetails) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionLabel(title: "Mind")
            Card {
                file(.soul, .heart, nil)
                RowDivider()
                file(.memory, .memory, details.factCount.map { Format.plural($0, "fact") })
                RowDivider()
                file(.playbook, .book, details.playbookNote)
            }
        }
        .padding(.top, 18)
        .id("mind")
    }

    private func file(_ file: MonoFile, _ icon: IconName, _ value: String?) -> some View {
        Button { store.path.append(.monos(.file(mono: mono, file: file))) } label: { ListRow(icon: icon, title: file.title, value: value) }
            .buttonStyle(RowButtonStyle())
    }

    private func link(_ title: String, _ subtitle: String?, _ icon: IconName, _ route: MonosRoute, pill: (text: String, style: StatusPill.Style)? = nil) -> some View {
        Button { store.path.append(.monos(route)) } label: { ListRow(icon: icon, title: title, subtitle: subtitle, pill: pill) }
            .buttonStyle(RowButtonStyle())
    }

    private func banner(_ ran: Ran) -> some View {
        Group {
            switch ran {
            case .sent(let name):
                Button { if let summary = store.mono(mono) { store.open(summary.chat) } } label: { MonoBanner(kind: .sent(name)) }
                    .buttonStyle(PressableStyle())
            case .busy: MonoBanner(kind: .busy)
            case .failed(let reason): Banner(icon: .warning, title: "Could not run it", subtitle: reason, style: .danger)
            }
        }
    }

    private func run(_ action: MonoDetails.Action) {
        guard let backend = store.monosBackend else { return }
        ran = nil
        Task {
            do {
                try await backend.run(action: action.id, of: mono)
                ran = .sent(action.name)
            } catch {
                let text = error.localizedDescription
                ran = text.localizedCaseInsensitiveContains("busy") ? .busy : .failed(text)
            }
        }
    }
}

/// The states of a Mono that S168 draws.
struct MonoBanner: View {
    enum Kind { case unavailable, notSaved, readOnly(String), busy, sent(String), browserStopped }
    let kind: Kind

    var body: some View {
        switch kind {
        case .unavailable: Banner(icon: .bot, title: "This Mono is not available", subtitle: "It was deleted or is not shared here.", style: .warning)
        case .notSaved: Banner(icon: .warning, title: "Could not save", subtitle: "Check the connection, then try again.", style: .danger)
        case .readOnly(let computer): Banner(icon: .keyhole, title: "This phone can only look", subtitle: "Ask \(computer) for Control.", style: .info)
        case .busy: Banner(icon: .hourglass, title: "The Mono is busy", subtitle: "Run it when its chat is idle.", style: .warning)
        case .sent(let action): Banner(icon: .success, title: "Sent to the chat", subtitle: action, style: .success, action: "Open")
        case .browserStopped: Banner(icon: .globe, title: "Ardia is not responding", subtitle: "Restart it on the computer.", style: .danger)
        }
    }
}

/// S168 (samples): every state side by side.
struct MonoProblemsScreen: View {
    let store: AppStore
    let mono: String

    var body: some View {
        Page(title: store.mono(mono)?.name ?? "Mono", subtitle: store.computer.name) {
            group("Instead of the chat", [.unavailable], top: 0)
            group("While you change it", [.notSaved, .readOnly(store.computer.name)])
            group("After you run an action", [.busy, .sent("Draft the release notes")])
            group("When its browser stops", [.browserStopped])
        }
    }

    private func group(_ title: String, _ kinds: [MonoBanner.Kind], top: CGFloat = 20) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            SectionLabel(title: title).padding(.bottom, -12)
            ForEach(kinds.indices, id: \.self) { MonoBanner(kind: kinds[$0]) }
        }
        .padding(.top, top)
    }
}

/// Seven days to a column, a column to a week, the newest on the right. The rows are
/// pressed together so that seven take the height the design gives the card.
private struct Contributions: View {
    let levels: [Int]
    private static let weeks = 26

    var body: some View {
        Canvas { context, size in
            let pitch = size.width / CGFloat(Self.weeks)
            // The last column may be a week that has not ended.
            let columns = (levels.count + 6) / 7
            let first = max(0, columns - Self.weeks) * 7
            for index in first..<levels.count {
                let column = index / 7 - first / 7, row = index % 7
                let cell = CGRect(x: CGFloat(column) * pitch, y: CGFloat(row) * size.height / 7, width: pitch - 2.5, height: size.height / 7 - 2)
                let level = levels[index]
                let color = level <= 0 ? Tone.raised : Tone.accent.opacity([0.22, 0.45, 0.7, 1][min(level, 4) - 1])
                context.fill(Path(roundedRect: cell, cornerRadius: 2.5), with: .color(color))
            }
        }
        .aspectRatio(CGFloat(Self.weeks) / 6.25, contentMode: .fit)
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .accessibilityElement()
        .accessibilityLabel("Contributions, \(levels.filter { $0 > 0 }.count) active days in 6 months")
    }
}
