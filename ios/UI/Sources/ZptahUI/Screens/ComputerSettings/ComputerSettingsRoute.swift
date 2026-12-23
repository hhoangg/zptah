import SwiftUI

/// The pages of part 4.7 computer settings. Add the page to `ComputerSettingsDestination`; nothing outside this folder changes.
public enum ComputerSettingsRoute: Hashable, Sendable {
    case overview
    case devices
    case usage
    case update
    case bugReport
    /// Slack, Dot and trusted sites (S87).
    case connections
}

struct ComputerSettingsDestination: View {
    let store: AppStore
    let route: ComputerSettingsRoute

    var body: some View {
        UpcomingScreen(title: "Computer settings")
    }
}
