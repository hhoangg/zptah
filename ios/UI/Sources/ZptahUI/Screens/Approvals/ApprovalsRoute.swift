import SwiftUI

/// The pages of part 3.8 approvals and questions. Add the page to `ApprovalsDestination`; nothing outside this folder changes.
public enum ApprovalsRoute: Hashable, Sendable {
    case request(id: String)
    case browser(id: String)
    case question(ChatRef, id: String)
    case plan(ChatRef, id: String)
    case allowed

    var title: String {
        switch self {
        case .request: "Approval"
        case .browser: "Browser approval"
        case .question: "Question"
        case .plan: "Plan"
        case .allowed: "Allowed actions"
        }
    }
}

struct ApprovalsDestination: View {
    let store: AppStore
    let route: ApprovalsRoute

    var body: some View {
        UpcomingScreen(title: route.title)
    }
}
