import SwiftUI

/// The pages of part 3.3 computers, connection states, search. Add the page to `ComputersDestination`; nothing outside this folder changes.
public enum ComputersRoute: Hashable, Sendable {
    case search
    case list
    case health
    case edit(computer: String)
    case linked(peer: String)
    /// One of the two "too old" screens (S146 and S147), for the sample app.
    case tooOld(computer: Bool)
}

struct ComputersDestination: View {
    let store: AppStore
    let route: ComputersRoute

    var body: some View {
        switch route {
        case .search: SearchScreen(store: store)
        case .list: ComputersScreen(store: store)
        case .health: HealthScreen(store: store)
        case .edit(let id): ComputerEditScreen(store: store, id: id)
        case .linked(let peer): LinkedComputerScreen(store: store, peer: peer)
        case .tooOld(let computer): TooOldSample(store: store, computer: computer)
        }
    }
}
