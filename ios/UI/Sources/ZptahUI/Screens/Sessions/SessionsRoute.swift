import SwiftUI

/// The pages of part 3.9 sessions. Add the page to `SessionsDestination`; nothing outside this folder changes.
public enum SessionsRoute: Hashable, Sendable {
    case new
    /// The states of a session that cannot be shown, side by side (S197, samples only).
    case unavailable
}

struct SessionsDestination: View {
    let store: AppStore
    let route: SessionsRoute

    var body: some View {
        switch route {
        case .new: NewSessionScreen(store: store)
        case .unavailable: UnavailableScreen(store: store)
        }
    }
}
