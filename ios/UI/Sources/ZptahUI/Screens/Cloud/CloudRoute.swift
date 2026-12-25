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
        switch route {
        case .instances: CloudInstancesScreen(store: store)
        case .settings: CloudSettingsScreen(store: store)
        case .projectDefaults(let id): CloudDefaultsScreen(store: store, projectId: id)
        }
    }
}
