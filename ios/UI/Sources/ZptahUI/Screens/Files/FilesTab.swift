import SwiftUI

/// Search above the tree of folders.
struct FilesTab: View {
    let store: AppStore
    let ref: ProjectRef
    @FocusState private var searching: Bool

    private var project: ProjectState { store.project }

    var body: some View {
        @Bindable var project = store.project
        VStack(alignment: .leading, spacing: 0) {
            SearchField(placeholder: "Search files", text: $project.query, focus: $searching)
                .padding(.top, 12)
            VStack(alignment: .leading, spacing: 0) {
                if project.query.trimmingCharacters(in: .whitespaces).isEmpty { tree } else { results }
            }
            .padding(.top, 14)
        }
        // A short wait, so the computer is not asked for every letter.
        .task(id: project.query) {
            let query = project.query
            guard !query.trimmingCharacters(in: .whitespaces).isEmpty else { return }
            try? await Task.sleep(for: .milliseconds(150))
            if !Task.isCancelled { await store.searchFiles(ref, query) }
        }
        .task { if project.focusesSearch { try? await Task.sleep(for: .milliseconds(600)); searching = true } }
    }

    @ViewBuilder private var tree: some View {
        switch project.folders[""] ?? .loading {
        case .loading:
            RowGroup([0, 1, 2, 3, 4, 5], id: \.self) { _ in SkeletonRow(dot: 20) }
                .accessibilityElement().accessibilityLabel("Loading the files")
        case .failed:
            folderFailed("")
        case .value(let entries):
            if entries.isEmpty {
                Banner(icon: .folder, title: "This folder is empty", subtitle: "There is nothing to open.", style: .info)
            } else {
                VStack(spacing: 0) {
                    ForEach(project.rows) { row in
                        TreeRowView(row: row, mark: project.marks[row.path]) { tap(row) }
                        if row.open { folderState(row) }
                    }
                }
                .background(Tone.surface)
                .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                Text("Hidden files such as .env are not shown on the phone.").type(.meta, Tone.muted).padding(.top, 10)
            }
        }
    }

    /// Under an open folder whose rows are not here.
    @ViewBuilder private func folderState(_ row: TreeRow) -> some View {
        switch project.folders[row.path] ?? .loading {
        case .loading: note("Loading…", row)
        case .failed: Button { Task { await store.loadFolder(ref, row.path) } } label: { note("Could not load this folder. Tap to retry.", row) }.buttonStyle(RowButtonStyle())
        case .value(let entries): if entries.isEmpty { note("This folder is empty", row) }
        }
    }

    private func note(_ text: String, _ row: TreeRow) -> some View {
        Text(text).type(.meta, Tone.muted)
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.leading, 64 + CGFloat(row.depth) * 20)
    }

    private func folderFailed(_ path: String) -> some View {
        Button { Task { await store.refreshFiles(ref) } } label: {
            Banner(icon: .folder, title: "Could not load this folder", subtitle: "Check the connection.", style: .danger, action: "Retry")
        }
        .buttonStyle(PressableStyle())
    }

    private func tap(_ row: TreeRow) {
        guard row.entry.isDirectory else {
            store.path.append(.files(.file(ref, path: row.path)))
            return
        }
        if project.expanded.remove(row.path) == nil {
            project.expanded.insert(row.path)
            Task { await store.loadFolder(ref, row.path) }
        }
    }

    @ViewBuilder private var results: some View {
        switch project.matches {
        case .loading:
            RowGroup([0, 1, 2], id: \.self) { _ in SkeletonRow(dot: 22) }
                .accessibilityElement().accessibilityLabel("Searching")
        case .failed:
            Banner(icon: .search, title: "Could not search", subtitle: "Check the connection.", style: .danger)
        case .value(let matches):
            if matches.isEmpty {
                Text("No file matches “\(project.query)”.").type(.body, Tone.muted).frame(maxWidth: .infinity).padding(.top, 24)
            } else {
                RowGroup(matches) { match in
                    Button { store.path.append(.files(.file(ref, path: match.path))) } label: {
                        ListRow(icon: .file, title: match.name, subtitle: match.folder.isEmpty ? nil : match.folder, trailing: .none)
                    }
                    .buttonStyle(RowButtonStyle())
                }
                Text("Shows the first 50 matches.").type(.meta, Tone.muted).padding(.top, 12)
            }
        }
    }
}

/// One line of the tree: a chevron for a folder, its icon, its name and its status letter.
struct TreeRowView: View {
    let row: TreeRow
    var mark: String?
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 0) {
                Group {
                    if row.entry.isDirectory { Icon(row.open ? .chevronDown : .chevronRight, size: 16).foregroundStyle(Tone.muted) }
                }
                .frame(width: 16)
                .padding(.trailing, 6)
                Icon(row.entry.isDirectory ? .folder : .file, size: 20).foregroundStyle(row.entry.isDirectory ? Tone.text : Tone.muted)
                    .padding(.trailing, 8)
                Text(row.entry.name)
                    .type(row.entry.isDirectory ? .label : .labelRegular, row.entry.ignored ? Tone.muted : Tone.text)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
                if let mark { Text(mark).type(.metaMedium, ChangeMark.color(mark)) }
            }
            .padding(.leading, 14 + CGFloat(row.depth) * 20)
            .padding(.trailing, 16)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(RowButtonStyle())
        .accessibilityElement(children: .ignore)
        .accessibilityAddTraits(.isButton)
        .accessibilityLabel([row.entry.name, row.entry.isDirectory ? (row.open ? "folder, open" : "folder") : nil, mark.map(ChangeMark.name)].compactMap { $0 }.joined(separator: ", "))
    }
}

/// The letters of git's status, as the computer's lists show them.
enum ChangeMark {
    static func color(_ letter: String) -> Color {
        switch letter {
        case "A", "U": Tone.success
        case "D": Tone.danger
        default: Tone.warning
        }
    }

    static func name(_ letter: String) -> String {
        switch letter {
        case "A": "added"
        case "U": "untracked"
        case "D": "deleted"
        default: "modified"
        }
    }
}
