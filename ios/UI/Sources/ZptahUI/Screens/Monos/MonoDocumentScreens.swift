import SwiftUI

/// S44: the soul, the memory and the playbook, to read only.
struct MonoFileScreen: View {
    let store: AppStore
    let mono: String
    @State var file: MonoFile
    @State private var texts: [MonoFile: String] = [:]
    @State private var failures: [MonoFile: String] = [:]

    var body: some View {
        let name = store.mono(mono)?.name ?? "Mono"
        Page(title: file.title, subtitle: "\(name) · viewing only") {
            Segmented(options: MonoFile.allCases.map { ($0.rawValue, $0.title) }, selected: file.rawValue) { file = MonoFile(rawValue: $0) ?? file }
            if let text = texts[file] {
                body(of: text)
                FootNote("Viewing only. \(file == .memory ? "Confirm or edit memory" : "Edit the \(file.title.lowercased())") on your computer.").padding(.top, 10)
            } else if let failure = failures[file] {
                Banner(icon: .warning, title: "Could not load", subtitle: failure, style: .danger).padding(.top, 16)
            } else {
                HStack(spacing: 8) { Spinner(); Text("Asking \(store.computer.name)…").type(.meta, Tone.muted) }.frame(maxWidth: .infinity, minHeight: 60)
            }
        }
        .task(id: file) {
            let wanted = file
            guard texts[wanted] == nil, let backend = store.monosBackend else { return }
            do { texts[wanted] = try await backend.file(wanted, of: mono); failures[wanted] = nil } catch { failures[wanted] = error.localizedDescription }
        }
    }

    @ViewBuilder private func body(of text: String) -> some View {
        let facts = file == .memory ? MemoryFact.parse(text) : []
        if !facts.isEmpty {
            factGroup(facts.filter { $0.confidence == .confirmed }, title: "Confirmed")
            factGroup(facts.filter { $0.confidence != .confirmed }, title: "Not confirmed yet")
        } else if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            FootNote("Nothing written yet.").padding(.top, 16)
        } else {
            MarkdownView(text: text).padding(.top, 16)
        }
    }

    @ViewBuilder private func factGroup(_ facts: [MemoryFact], title: String) -> some View {
        if !facts.isEmpty {
            SectionLabel(title: title).padding(.top, title == "Confirmed" ? 16 : 14)
            VStack(spacing: 10) {
                ForEach(facts) { fact in
                    VStack(alignment: .leading, spacing: 10) {
                        Text(fact.text).type(.labelRegular)
                        HStack(spacing: 8) {
                            switch fact.confidence {
                            case .confirmed: StatusPill(text: "Confirmed by you", style: .success)
                            case .unverified: StatusPill(text: "Unverified", style: .neutral)
                            case .disputed: StatusPill(text: "Disputed", style: .warning)
                            case nil: EmptyView()
                            }
                            if !fact.meta.isEmpty { Text(fact.meta).type(.caption, Tone.muted) }
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }
}

/// S45: a habit and its last runs.
struct MonoHabitScreen: View {
    let store: AppStore
    let mono: String
    let habit: String
    @State private var details: MonoDetails?

    var body: some View {
        let name = store.mono(mono)?.name ?? "Mono"
        let item = details?.habits.first { $0.id == habit }
        Page(title: item?.name ?? "Habit", subtitle: "Habit of \(name)") {
            Loading(store: store, load: { try await $0.details(of: mono) }, value: $details) { details in
                if let item = details.habits.first(where: { $0.id == habit }) {
                    content(item, name: name)
                } else {
                    FootNote("This habit is no longer there.")
                }
            }
        }
    }

    @ViewBuilder private func content(_ habit: MonoDetails.Habit, name: String) -> some View {
        Card {
            row("Schedule", habit.schedule, .calendar)
            if let next = habit.nextRun {
                RowDivider()
                row("Next run", next, .clock)
            }
            if let last = habit.lastRun {
                RowDivider()
                row("Last run", last, .success)
            }
        }
        if !habit.instructions.isEmpty {
            SectionLabel(title: "Instructions").padding(.top, 18)
            Text(habit.instructions).type(.labelRegular)
                .padding(.horizontal, 16).padding(.vertical, 14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
        }
        if !habit.runs.isEmpty {
            SectionLabel(title: "Recent runs").padding(.top, 18)
            RowGroup(habit.runs) { run in
                HStack(spacing: 14) {
                    Icon(run.failed ? .cancelCircle : .success).foregroundStyle(run.failed ? Tone.danger : Tone.success)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(run.title).type(.row)
                        if !run.note.isEmpty { Text(run.note).type(.caption, Tone.muted).lineLimit(2) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Text(run.duration).type(.meta, Tone.muted)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 7)
                .frame(minHeight: 52)
                .accessibilityElement(children: .combine)
                .accessibilityLabel("\(run.title), \(run.failed ? "failed" : "done"), \(run.note), \(run.duration)")
            }
        }
        FootNote("Change habits on your computer, or ask \(name) in chat.").padding(.top, 18)
    }

    private func row(_ title: String, _ value: String, _ icon: IconName) -> some View {
        ListRow(icon: icon, title: title, value: value, trailing: .none)
    }
}

/// The sessions a Mono started. They are not in the user's own session list.
struct MonoSessionsScreen: View {
    let store: AppStore
    let mono: String
    @State private var sessions: [SessionSummary]?

    var body: some View {
        Page(title: "Sessions it started", subtitle: store.mono(mono)?.name) {
            let shown = store.monosBackend?.sessions(of: mono) ?? []
            if shown.isEmpty {
                FootNote("No session is listed for this Mono.")
            } else {
                RowGroup(shown) { session in
                    Button { store.open(session.chat) } label: { SessionRow(session: session, now: store.clock()) }.buttonStyle(RowButtonStyle())
                }
            }
        }
    }
}
