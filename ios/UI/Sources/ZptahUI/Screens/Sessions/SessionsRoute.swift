import SwiftUI

/// The pages of part 3.9 sessions. Add the page to `SessionsDestination`; nothing outside this folder changes.
public enum SessionsRoute: Hashable, Sendable {
    case new

    var title: String {
        switch self {
        case .new: "New session"
        }
    }
}

struct SessionsDestination: View {
    let store: AppStore
    let route: SessionsRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
