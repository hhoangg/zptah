import SwiftUI

/// A working copy of the computer: its files (S66), its changes (S68) and its branch (S70).
struct ProjectScreen: View {
    let store: AppStore
    let ref: ProjectRef
    @State var tab: ProjectTab

    private var project: ProjectState { store.project }

    var body: some View {
        Page(title: ref.name, subtitle: ref.branch.isEmpty ? nil : ref.branch, action: refresh, back: nil) {
            if ref.cloud {
                Banner(icon: .cloud, title: "Files are not available", subtitle: "Cloud sessions keep them there.", style: .warning)
            } else {
                Segmented(options: [("files", "Files"), ("changes", "Changes"), ("git", "Git")], selected: "\(tab)") { id in
                    tab = ProjectTab.allCases.first { "\($0)" == id } ?? .files
                    project.problem = nil
                }
                if store.showsStateGallery, tab == .git {
                    GitProblemGallery(computer: store.computer.name)
                } else {
                    switch tab {
                    case .files: FilesTab(store: store, ref: ref)
                    case .changes: ChangesTab(store: store, ref: ref)
                    case .git: GitTab(store: store, ref: ref) { tab = .changes }
                    }
                }
            }
        } footer: {
            footer
        }
        .bottomSheet(item: Binding(get: { project.sheet }, set: { project.sheet = $0 }), height: { sheetHeight($0) }) { sheet in
            WorkSheetView(store: store, ref: ref, sheet: sheet)
        }
        .task(id: ref) {
            project.open(ref)
            if !ref.cloud {
                await store.refreshFiles(ref)
                await store.loadChanges(ref)
            }
        }
    }

    @ViewBuilder private var footer: some View {
        if !ref.cloud {
            if store.showsStateGallery, tab == .git {
                Button { Task { await store.loadChanges(ref) } } label: { Label { Text("Refresh") } icon: { Icon(.refresh, size: 18) } }
                    .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                    .padding(.horizontal, Metric.margin)
            } else if tab == .changes, store.canWriteGit, let staged = project.changes.value?.committed.count, staged > 0 {
                Button { project.problem = nil; project.sheet = .commit } label: {
                    Label { Text(staged == 1 ? "Commit 1 file" : "Commit \(staged) files") } icon: { Icon(.check, size: 18) }
                }
                .buttonStyle(PillButtonStyle(height: 50))
                .padding(.horizontal, Metric.margin)
            } else if tab == .git, let git = project.git.value {
                GitFooter(store: store, ref: ref, git: git)
            }
        }
    }

    private func sheetHeight(_ sheet: WorkSheet) -> CGFloat {
        switch sheet {
        case .commit: 640
        case .confirm(let step):
            (step == .pullRequest ? 430 : (project.asked ?? project.git.value).map { PushQuestion(step, $0, computer: store.computer.name).toDefault } == true ? 470 : 500)
                + (project.askedAgain || project.problem != nil ? 90 : 0)
        case .link: 500
        }
    }

    private var refresh: (icon: IconName, label: String, run: () -> Void)? {
        ref.cloud ? nil : (.refresh, "Refresh", { Task { await store.refreshFiles(ref); await store.loadChanges(ref) } })
    }
}
