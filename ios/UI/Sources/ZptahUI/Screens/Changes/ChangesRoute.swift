import SwiftUI

/// The pages of part 4.4 changes and git. Add the page to `ChangesDestination`; nothing outside this folder changes.
public enum ChangesRoute: Hashable, Sendable {
    /// The diff of one changed file.
    case diff(ProjectRef, path: String)
}

struct ChangesDestination: View {
    let store: AppStore
    let route: ChangesRoute

    var body: some View {
        switch route {
        case .diff(let ref, let path): DiffScreen(store: store, ref: ref, path: path)
        }
    }
}
