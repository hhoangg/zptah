import SwiftUI

/// The pages of part 4.8 account and this phone. Add the page to `PreferencesDestination`; nothing outside this folder changes.
public enum PreferencesRoute: Hashable, Sendable {
    case notifications
    case appearance
    case security
    case profile
    case invites
    case deleteAccount
    /// An unknown link or a screen that failed (S228).
    case notFound
}

struct PreferencesDestination: View {
    let store: AppStore
    let route: PreferencesRoute

    var body: some View {
        UpcomingScreen(title: "Settings")
    }
}
