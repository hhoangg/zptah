import SwiftUI

/// The pages of part 3.1 sign-in, register, recover. Add the page to `SignInDestination`; nothing outside this folder changes.
public enum SignInRoute: Hashable, Sendable {
    case register
    case recover
    case recoveryCodes
    case addPasskey

    var title: String {
        switch self {
        case .register: "Create your account"
        case .recover: "Recover your account"
        case .recoveryCodes: "Recovery codes"
        case .addPasskey: "Add a passkey"
        }
    }
}

struct SignInDestination: View {
    let store: AppStore
    let route: SignInRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
