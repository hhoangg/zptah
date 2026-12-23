import SwiftUI

/// A working copy of the computer: its files (S66, S202).
struct ProjectScreen: View {
    let store: AppStore
    let ref: ProjectRef
    @State var tab: ProjectTab

    var body: some View {
        Page(title: ref.name, subtitle: ref.branch.isEmpty ? nil : ref.branch, action: refresh) {
            if ref.cloud {
                Banner(icon: .cloud, title: "Files are not available", subtitle: "Cloud sessions keep them there.", style: .warning)
            } else {
                FilesTab(store: store, ref: ref)
            }
        }
        .task(id: ref) {
            store.project.open(ref)
            if !ref.cloud { await store.refreshFiles(ref) }
        }
    }

    private var refresh: (icon: IconName, label: String, run: () -> Void)? {
        ref.cloud ? nil : (.refresh, "Refresh", { Task { await store.refreshFiles(ref) } })
    }
}
