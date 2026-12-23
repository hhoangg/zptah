import SwiftUI

/// The pages of part 4.1 and 4.2, the vault. Add the page to `VaultDestination`; nothing outside this folder changes.
public enum VaultRoute: Hashable, Sendable {
    case list
    case entry(id: String)
    case add
    case edit(id: String)
}

struct VaultDestination: View {
    let store: AppStore
    let route: VaultRoute

    var body: some View {
        UpcomingScreen(title: "Vault")
    }
}
