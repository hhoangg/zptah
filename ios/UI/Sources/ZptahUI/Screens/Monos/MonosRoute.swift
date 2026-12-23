import SwiftUI

/// The pages of part 3.6 Monos. Add the page to `MonosDestination`; nothing outside this folder changes.
public enum MonosRoute: Hashable, Sendable {
    case list
    case create
    case details(mono: String)
    case document(mono: String, name: String)
    case tasks(mono: String)
    case log(mono: String)
    case edit(mono: String)
    case browser(mono: String)

    var title: String {
        switch self {
        case .list: "Monos"
        case .create: "New Mono"
        case .details: "Mono details"
        case .document: "Document"
        case .tasks: "Tasks"
        case .log: "Action log"
        case .edit: "Edit Mono"
        case .browser: "Browser access"
        }
    }
}

struct MonosDestination: View {
    let store: AppStore
    let route: MonosRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
