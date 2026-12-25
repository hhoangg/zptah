import SwiftUI

/// The pages of part 3.8 approvals and questions. Add the page to `ApprovalsDestination`; nothing outside this folder changes.
public enum ApprovalsRoute: Hashable, Sendable {
    /// The pending request of a chat; `id` picks one when there are several.
    case request(ChatRef, id: String?)
    case browser(ChatRef, id: String)
    case question(ChatRef)
    case plan
    case allowed(AllowedScope)
    case risk
    /// S175, the sample app only.
    case answerStates
}

struct ApprovalsDestination: View {
    let store: AppStore
    let route: ApprovalsRoute

    var body: some View {
        switch route {
        case .request(let chat, let id): ApprovalScreen(store: store, chat: chat, requestId: id, page: .approvals(route))
        case .browser(let chat, let id): BrowserApprovalScreen(store: store, chat: chat, cardId: id)
        case .question(let chat): QuestionScreen(store: store, chat: chat)
        case .plan: PlanScreen(store: store)
        case .allowed(let scope): AllowedActionsScreen(store: store, scope: scope)
        case .risk: RiskScreen()
        case .answerStates: AnswerStatesScreen(store: store)
        }
    }
}
