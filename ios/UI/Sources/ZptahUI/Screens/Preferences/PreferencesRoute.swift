import SwiftUI

/// The pages of part 4.8 account and this phone. Add the page to `PreferencesDestination`; nothing outside this folder changes.
public enum PreferencesRoute: Hashable, Sendable {
    case notifications
    /// What widgets show (S288), and which Monos they offer.
    case widgets
    case widgetMonos
    case appearance
    /// The photo behind the chats of one project (S218).
    case chatBackground(project: String)
    case connected
    case security
    case passkey(id: String)
    case profile
    case invites
    case search
    /// An unknown link or a screen that failed (S228).
    case notFound
}

struct PreferencesDestination: View {
    let store: AppStore
    let route: PreferencesRoute

    var body: some View {
        switch route {
        case .notifications: NotificationSettingsScreen(store: store)
        case .widgets: WidgetSettingsScreen(store: store)
        case .widgetMonos: WidgetMonosScreen(store: store)
        case .appearance: AppearanceScreen(store: store)
        case .chatBackground(let project): ChatBackgroundScreen(store: store, project: project)
        case .connected: StayConnectedPage(store: store)
        case .security: SecurityScreen(store: store)
        case .passkey(let id): PasskeyScreen(store: store, id: id)
        case .profile: ProfileScreen(store: store)
        case .invites: InvitesScreen(store: store)
        case .search: SettingsSearchScreen(store: store)
        case .notFound: UpcomingScreen(title: "Settings")
        }
    }
}
