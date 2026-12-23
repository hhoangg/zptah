import SwiftUI

/// The pages of part 3.7 Chief. Add the page to `ChiefDestination`; nothing outside this folder changes.
public enum ChiefRoute: Hashable, Sendable {
    case chat
    case details

    var title: String {
        switch self {
        case .chat: "Chief"
        case .details: "Chief details"
        }
    }
}

struct ChiefDestination: View {
    let store: AppStore
    let route: ChiefRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
