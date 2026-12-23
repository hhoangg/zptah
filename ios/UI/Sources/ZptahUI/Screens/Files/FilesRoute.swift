import SwiftUI

/// The pages of part 4.3 files. Add the page to `FilesDestination`; nothing outside this folder changes.
public enum FilesRoute: Hashable, Sendable {
    /// A project with its three tabs: files, changes and git.
    case project(ProjectRef, tab: ProjectTab)
    case file(ProjectRef, path: String)
}

struct FilesDestination: View {
    let store: AppStore
    let route: FilesRoute

    var body: some View {
        UpcomingScreen(title: "Files")
    }
}
