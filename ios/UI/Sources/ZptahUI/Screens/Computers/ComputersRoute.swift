import SwiftUI

/// The pages of part 3.3 computers, connection states, search. Add the page to `ComputersDestination`; nothing outside this folder changes.
public enum ComputersRoute: Hashable, Sendable {
    case search
    case list
    case health(computer: String)
    case edit(computer: String)
    case linked(computer: String)

    var title: String {
        switch self {
        case .search: "Search"
        case .list: "Computers"
        case .health: "Computer health"
        case .edit: "Name and look"
        case .linked: "Linked computer"
        }
    }
}

struct ComputersDestination: View {
    let store: AppStore
    let route: ComputersRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
