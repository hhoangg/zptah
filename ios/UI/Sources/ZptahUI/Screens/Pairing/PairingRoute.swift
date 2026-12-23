import SwiftUI

/// The pages of part 3.2 pairing and first run. Add the page to `PairingDestination`; nothing outside this folder changes.
public enum PairingRoute: Hashable, Sendable {
    case onboarding
    case pair
    case approveComputer(code: String)
    case waiting
    case selection
    case fingerprint
    case blocked

    var title: String {
        switch self {
        case .onboarding: "Set up"
        case .pair: "Pair a computer"
        case .approveComputer: "Approve this computer"
        case .waiting: "Waiting for confirmation"
        case .selection: "Choose what to show"
        case .fingerprint: "Check the fingerprint"
        case .blocked: "Connection stopped"
        }
    }
}

struct PairingDestination: View {
    let store: AppStore
    let route: PairingRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
