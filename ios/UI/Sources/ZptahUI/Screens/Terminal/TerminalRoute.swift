import SwiftUI

/// The pages of part 4.5 terminal. Add the page to `TerminalDestination`; nothing outside this folder changes.
public enum TerminalRoute: Hashable, Sendable {
    case terminal(ProjectRef)
}

struct TerminalDestination: View {
    let store: AppStore
    let route: TerminalRoute

    var body: some View {
        UpcomingScreen(title: "Terminal")
    }
}
