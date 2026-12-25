/// What approvals and questions need beyond `Backend`.
@MainActor
public protocol ApprovalsBackend: Backend {
    func answer(_ card: BrowserApproval, with answer: ApprovalPolicy.BrowserAnswer) async throws
    /// The first touch of a timed question: the agent stops waiting to carry on by itself.
    func keepOpen(_ question: QuestionRequest, in chat: ChatStore) async throws
}

/// The list of steps allowed without asking. No computer keeps one, so only the sample backend has it; the screens that
/// lead there show nothing without it.
@MainActor
public protocol AllowListBackend: Backend {
    func allowedActions(_ scope: AllowedScope) -> AllowedList
    func revoke(_ ids: [String], in scope: AllowedScope)
    /// The entry whose confirmation is open when the screen appears, for a design state.
    var confirmOnOpen: String? { get }
}

public enum AllowedScope: Hashable, Sendable {
    case session(ChatRef)
    case computer
}
