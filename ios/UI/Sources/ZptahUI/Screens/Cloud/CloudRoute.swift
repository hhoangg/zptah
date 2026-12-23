import SwiftUI

/// The pages of part 4.6 cloud. Add the page to `CloudDestination`; nothing outside this folder changes.
public enum CloudRoute: Hashable, Sendable {
    case instances
    case settings
    case projectDefaults(projectId: String)
}

struct CloudDestination: View {
    let store: AppStore
    let route: CloudRoute

    var body: some View {
        UpcomingScreen(title: "Cloud")
    }
}
