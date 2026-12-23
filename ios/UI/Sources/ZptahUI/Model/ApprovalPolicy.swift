/// What this phone may answer. The rules are the owner's decisions of 23 December 2026, in one place, so that no screen
/// can offer more than they allow. The computer checks every answer again.
public enum ApprovalPolicy {
    public enum Answer: Hashable, Sendable { case deny, allowOnce, allowForSession }

    public static func answers(for request: ApprovalRequest, canControl: Bool, supportsAlwaysAllow: Bool) -> [Answer] {
        guard canControl else { return [] }
        // Payments and a saved password on another site are approved on the computer.
        if request.kind == .payment || request.kind == .savedPassword { return [.deny] }
        // Never allow what cannot be read in full.
        if request.truncated { return [.deny] }
        var answers: [Answer] = [.deny, .allowOnce]
        if supportsAlwaysAllow, request.kind == .editFiles, request.risk == .low { answers.append(.allowForSession) }
        return answers
    }

    /// Allow in a notification: low risk only. A request without a risk level counts as high.
    public static func canAllowFromNotification(_ request: ApprovalRequest, canControl: Bool) -> Bool {
        request.risk == .low && answers(for: request, canControl: canControl, supportsAlwaysAllow: false).contains(.allowOnce)
    }

    /// Why there is no Allow button, in words for the card.
    public static func note(for request: ApprovalRequest, canControl: Bool) -> String? {
        if !canControl { return "This phone can read, not answer." }
        switch request.kind {
        case .payment, .savedPassword: return "Approve it on the computer. You can deny it here."
        default: return request.truncated ? "Too long to show here. Approve it on the computer." : nil
        }
    }
}
