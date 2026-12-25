import SwiftUI

/// The pages of part 4.3 files. Add the page to `FilesDestination`; nothing outside this folder changes.
public enum FilesRoute: Hashable, Sendable {
    /// A project with its tabs.
    case project(ProjectRef, tab: ProjectTab)
    case file(ProjectRef, path: String)
}

struct FilesDestination: View {
    let store: AppStore
    let route: FilesRoute

    var body: some View {
        switch route {
        case .project(let ref, let tab): ProjectScreen(store: store, ref: ref, tab: tab)
        case .file(let ref, let path): FileScreen(store: store, ref: ref, path: path)
        }
    }
}
