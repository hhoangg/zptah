import SwiftUI

/// The pages of part 3.1 sign-in, register, recover. They need no computer: each is a view that takes values and
/// actions, used by the app before a computer is chosen and by the sample app.
public enum SignInRoute: Hashable, Sendable {
    case register
    case recover
    case recoveryCodes
    case addPasskey
}

struct SignInDestination: View {
    let store: AppStore
    let route: SignInRoute

    var body: some View {
        // Signed in already: these pages are reached only from the account screens of part 4.8.
        UpcomingScreen(title: "Account")
    }
}
