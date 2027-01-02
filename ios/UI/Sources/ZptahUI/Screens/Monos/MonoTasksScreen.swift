import SwiftUI

/// S46: the task board of a Mono.
struct MonoTasksScreen: View {
    let store: AppStore
    let mono: String
    @State private var showClosed = false
    @State private var failure: String?

    var body: some View {
        let name = store.mono(mono)?.name ?? "Mono"
        let board = store.monoBoards[mono]
        Page(title: "Mono tasks", subtitle: board.map { "\(name) · \($0.open) open" } ?? name) {
            if let board {
                if board.open == 0 { FootNote("Nothing open. The Mono keeps pull requests waiting for a review and anything waiting for your decision here.") }
                ForEach(MonoTask.Lane.allCases, id: \.self) { lane in
                    let tasks = board.tasks.filter { $0.lane == lane }
                    if !tasks.isEmpty, lane != .closed || showClosed {
                        VStack(alignment: .leading, spacing: 0) {
                            Text("\(lane.title) · \(tasks.count)").type(.metaMedium, lane == .needsYou ? Tone.warning : Tone.muted)
                                .padding(.horizontal, 4).padding(.bottom, 8).accessibilityAddTraits(.isHeader)
                            RowGroup(tasks) { task in row(task) }
                        }
                        .padding(.bottom, 18)
                    }
                }
                if board.closed > 0 {
                    Button(showClosed ? "Hide closed" : "Show closed (\(board.closed))") { showClosed.toggle() }
                        .buttonStyle(PillButtonStyle(variant: .ghost))
                        .padding(.top, -4)
                }
            } else if let failure {
                Banner(icon: .warning, title: "Could not load", subtitle: failure, style: .danger)
            } else {
                HStack(spacing: 8) { Spinner(); Text("Asking \(store.computer.name)…").type(.meta, Tone.muted) }.frame(maxWidth: .infinity, minHeight: 44)
            }
        }
        .task {
            guard let backend = store.monosBackend else { return }
            do { store.monoBoards[mono] = try await backend.board(of: mono) } catch { failure = error.localizedDescription }
        }
    }

    private func row(_ task: MonoTask) -> some View {
        Button { store.monoSheet = .task(mono: mono, id: task.id) } label: {
            ListRow(icon: icon(task.lane), title: task.title, subtitle: task.line, iconColor: task.lane == .needsYou ? Tone.warning : task.lane == .doing ? Tone.accent : Tone.text)
        }
        .buttonStyle(RowButtonStyle())
    }

    private func icon(_ lane: MonoTask.Lane) -> IconName {
        switch lane {
        case .needsYou: .alert
        case .doing: .spinner
        case .waiting: .clock
        case .todo: .circle
        case .closed: .success
        }
    }
}

/// A note typed for a task. It is cleared only once the computer has it.
@MainActor
@Observable
final class TaskNoteDraft {
    var text = ""
    var writing = false
    private(set) var adding = false
    private(set) var problem: String?

    var trimmed: String { String(text.trimmingCharacters(in: .whitespacesAndNewlines).prefix(2000)) }

    func add(to task: String, of mono: String, in store: AppStore) async {
        guard !adding, !trimmed.isEmpty else { return }
        guard store.canAnswerNow, let backend = store.monosBackend else { problem = "\(store.computer.name) cannot be changed from here now"; return }
        adding = true
        defer { adding = false }
        problem = nil
        let sent = text
        do {
            store.monoBoards[mono] = try await backend.change(.note(trimmed), task: task, of: mono)
            if text == sent { text = ""; writing = false }
        } catch {
            problem = error.localizedDescription
        }
    }
}

/// S47: what can be done with one task.
struct MonoTaskSheet: View {
    let store: AppStore
    let mono: String
    let id: String
    @State private var note = TaskNoteDraft()
    @State private var confirming = false
    @FocusState private var typing: Bool

    var body: some View {
        let task = store.monoBoards[mono]?.tasks.first { $0.id == id }
        let control = store.canAnswerNow
        SheetScaffold(title: "Task", onDone: { store.monoSheet = nil }) {
            if let task {
                VStack(alignment: .leading, spacing: 0) {
                    Text(task.title).type(.headline).accessibilityAddTraits(.isHeader)
                    Text(task.about ?? task.line).type(.labelRegular, Tone.soft).padding(.top, 6)
                    if control, task.lane != .closed {
                        Text("Priority").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, 16)
                        Segmented(options: MonoTask.Priority.allCases.map { ($0.rawValue, $0.label) }, selected: task.priority.rawValue) { value in
                            if let priority = MonoTask.Priority(rawValue: value), priority != task.priority { change(.priority(priority)) }
                        }
                        .padding(.top, 8)
                    }
                    if !task.notes.isEmpty {
                        Text("Notes").type(.metaMedium, Tone.muted).padding(.horizontal, 4).padding(.top, 16)
                        ForEach(task.notes.indices, id: \.self) { index in
                            VStack(alignment: .leading, spacing: 4) {
                                Text(task.notes[index].byline).type(.caption, Tone.muted)
                                Text(task.notes[index].body).type(.labelRegular)
                            }
                            .padding(.horizontal, 14).padding(.vertical, 12)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Tone.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .padding(.top, 8)
                        }
                    }
                    if control {
                        if note.writing {
                            VStack(alignment: .trailing, spacing: 8) {
                                TextField("A note for the Mono", text: $note.text, axis: .vertical)
                                    .type(.body).focused($typing).lineLimit(1...4)
                                    .padding(.horizontal, 16).padding(.vertical, 14)
                                    .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                                if let problem = note.problem { Text(problem).type(.meta, Tone.danger).frame(maxWidth: .infinity, alignment: .leading) }
                                Button(note.adding ? "Adding…" : "Add note") { Task { await note.add(to: id, of: mono, in: store) } }
                                    .buttonStyle(PillButtonStyle(height: 40, fillsWidth: false))
                                    .disabled(note.adding || note.trimmed.isEmpty)
                            }
                            .padding(.top, 8)
                        } else {
                            Card {
                                Button { note.writing = true; typing = true } label: { ListRow(icon: .edit, title: "Add a note for the Mono", trailing: .none) }
                                    .buttonStyle(RowButtonStyle())
                            }
                            .padding(.top, 8)
                        }
                        Card {
                            Button { change(task.lane == .closed ? .reopen : .done); store.monoSheet = nil } label: {
                                ListRow(icon: task.lane == .closed ? .undo : .success, title: task.lane == .closed ? "Reopen" : "Mark done", trailing: .none)
                            }
                            .buttonStyle(RowButtonStyle())
                            RowDivider()
                            Button { confirming = true } label: { ListRow(icon: .trash, title: "Delete task", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                                .buttonStyle(RowButtonStyle())
                        }
                        .padding(.top, 14)
                    }
                }
            } else {
                FootNote("This task is no longer on the board.")
            }
        }
        .confirmationDialog("Delete this task?", isPresented: $confirming, titleVisibility: .visible) {
            Button("Delete", role: .destructive) { change(.delete); store.monoSheet = nil }
        } message: {
            Text("It is removed from the board. The Mono can no longer see it.")
        }
    }

    private func change(_ change: MonoTaskChange) {
        let mono = mono, id = id
        store.monoChange { [store] backend in store.monoBoards[mono] = try await backend.change(change, task: id, of: mono) }
    }
}
