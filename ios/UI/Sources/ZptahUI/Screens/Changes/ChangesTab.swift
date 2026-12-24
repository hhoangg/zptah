import SwiftUI

/// The uncommitted changes (S68), or that there are none (S90).
struct ChangesTab: View {
    let store: AppStore
    let ref: ProjectRef

    private var project: ProjectState { store.project }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let problem = project.problem, project.sheet == nil { GitNotice(problem: problem, computer: store.computer.name).padding(.top, 12) }
            switch project.changes {
            case .loading:
                RowGroup([0, 1, 2], id: \.self) { _ in SkeletonRow(dot: 22) }.padding(.top, 14)
                    .accessibilityElement().accessibilityLabel("Loading the changes")
            case .failed(let failure):
                ReadFailed(failure: failure, computer: store.computer.name) { Task { await store.loadChanges(ref) } }.padding(.top, 14)
            case .value(let changes):
                if changes.files.isEmpty { clean(changes) } else { list(changes) }
            }
        }
    }

    @ViewBuilder private func list(_ changes: ProjectChanges) -> some View {
        HStack {
            Text(changes.summary).type(.label)
            Spacer()
            if store.canWriteGit {
                let all = changes.unstaged.isEmpty
                Button { Task { await store.runGit(ref, all ? .unstageAll : .stageAll) } } label: {
                    Text(all ? "Unstage all" : "Stage all").type(.metaMedium, Tone.accent).touchTarget(height: 18)
                }
                .buttonStyle(PressableStyle())
                .disabled(project.working)
            }
        }
        .frame(minHeight: 24)
        .padding(.top, 12)
        section("Staged", changes.staged, top: 10)
        section("Changes", changes.unstaged, top: changes.staged.isEmpty ? 10 : 19)
        if let file = changes.unstaged.first(where: { !$0.lines.isEmpty }) { preview(file).padding(.top, 14) }
    }

    @ViewBuilder private func section(_ title: String, _ files: [ChangedFile], top: CGFloat) -> some View {
        if !files.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                SectionLabel(title: "\(title) · \(files.count)")
                RowGroup(files) { row($0) }
            }
            .padding(.top, top)
        }
    }

    private func row(_ file: ChangedFile) -> some View {
        HStack(spacing: 0) {
            Button { Task { await store.runGit(ref, file.isStaged ? .unstage([file.path]) : .stage([file.path])) } } label: {
                Icon(file.isStaged ? .check : .circle, size: 22)
                    .foregroundStyle(file.isStaged ? Tone.success : file.isPartlyStaged ? Tone.warning : Tone.text)
                    .frame(width: 52)
                    .frame(maxHeight: .infinity)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .disabled(!store.canWriteGit || project.working)
            .accessibilityLabel("\(file.isStaged ? "Unstage" : "Stage") \(ProjectPath.name(file.path))")
            Button { store.path.append(.changes(.diff(ref, path: file.path))) } label: {
                HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(HiddenText.name(ProjectPath.name(file.path))).type(.row).lineLimit(1)
                        Text([HiddenText.name(ProjectPath.folder(file.path)), file.status, file.isPartlyStaged ? "partly staged" : ""].filter { !$0.isEmpty }.joined(separator: " · ")).type(.meta, Tone.muted).lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Text(file.stat).type(.labelRegular, Tone.muted)
                }
                .padding(.trailing, 16)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
            }
            .buttonStyle(RowButtonStyle())
        }
        .frame(minHeight: 66)
        .fixedSize(horizontal: false, vertical: true)
    }

    /// The first changed lines of one file, to open its diff.
    private func preview(_ file: ChangedFile) -> some View {
        let first = file.lines.firstIndex { $0.kind == .add || $0.kind == .del } ?? 0
        let shown = Array(file.lines.dropFirst(max(0, first - 1)).prefix(5))
        return Button { store.path.append(.changes(.diff(ref, path: file.path))) } label: {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 8) {
                    Icon(.file, size: 18).foregroundStyle(Tone.muted)
                    Text(HiddenText.name(file.path)).type(.metaMedium).lineLimit(1).truncationMode(.middle)
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 40)
                VStack(spacing: 1) { ForEach(Array(shown.enumerated()), id: \.offset) { PatchLineView(line: $0.element, wraps: false, clips: true) } }
                    .padding(.bottom, 8)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Tone.surface)
            .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
        .buttonStyle(PressableStyle())
    }

    @ViewBuilder private func clean(_ changes: ProjectChanges) -> some View {
        EmptyState(icon: .success, iconColor: Tone.success, title: "No changes", message: "Your working tree is clean.\nEdits by sessions show up here.", spacing: 10, width: 320)
            .padding(.top, 41)
        if let git = project.git.value {
            RowGroup([0, 1], id: \.self) { index in
                if index == 0 {
                    ListRow(icon: .branch, title: "Branch", value: git.detached ? "Detached at \(git.branch)" : git.branch, trailing: .none)
                } else {
                    ListRow(icon: .commit, title: "Ahead / behind", value: "\(git.ahead) / \(git.behind)", trailing: .none)
                }
            }
            .padding(.top, 28)
            if store.canPushGit, let step = git.syncStep {
                Button { Task { await store.askPush(ref, step) } } label: {
                    Label { Text(step == .publish ? "Publish branch" : "Sync") } icon: { Icon(.refresh, size: 18) }
                }
                .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                .disabled(project.working)
                .padding(.top, 18)
            }
        }
    }
}

/// A read that did not come back.
struct ReadFailed: View {
    let failure: FileFailure
    let computer: String
    let retry: () -> Void

    var body: some View {
        if failure == .notRepository {
            GitNotice(problem: .notRepository, computer: computer)
        } else {
            Button(action: retry) {
                Banner(icon: .warning, title: failure == .offline ? "\(computer) is offline" : "Could not load", subtitle: "Check the connection.", style: .danger, action: "Retry")
            }
            .buttonStyle(PressableStyle())
        }
    }
}
