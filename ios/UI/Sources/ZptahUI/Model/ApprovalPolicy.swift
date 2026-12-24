/// What this phone may answer. The rules are the owner's decisions of 23 December 2026, in one place, so that no screen
/// can offer more than they allow. The computer checks every answer again.
public enum ApprovalPolicy {
    public enum Answer: Hashable, Sendable { case deny, allowOnce, allowForSession }
    public enum BrowserAnswer: Hashable, Sendable { case deny, allowOnce, allowConversation }

    public static func answers(for request: ApprovalRequest, canControl: Bool, supportsAlwaysAllow: Bool) -> [Answer] {
        guard canControl else { return [] }
        // Payments and a saved password on another site are approved on the computer.
        if isAboutMoney(request) { return [.deny] }
        // The computer refuses Allow from a phone, for example when the whole request could not be sent.
        if request.desktopOnly || request.isCut || request.needsDesktop { return [.deny] }
        var answers: [Answer] = [.deny, .allowOnce]
        // File edits only, and only where the computer offers it. Never decided by the risk level: that describes this
        // one request, and this answer covers later ones.
        if supportsAlwaysAllow, request.canRemember, request.kind == .editFiles { answers.append(.allowForSession) }
        return answers
    }

    public static func isAboutMoney(_ request: ApprovalRequest) -> Bool {
        request.kind == .payment || request.kind == .savedPassword || request.risk == .payment
    }

    /// A browser card follows the computer's `answerable`; money, bank, wallet and vault cards are Deny only whatever
    /// it says. "Allow in this conversation" is there when the computer offers it on the card, whatever the risk level.
    public static func answers(for card: BrowserApproval, canControl: Bool, remoteApprovals: Bool) -> [BrowserAnswer] {
        guard canControl, remoteApprovals else { return [] }
        if !card.answerable || card.isCut || card.needsDesktop || card.isAboutMoney { return [.deny] }
        var answers: [BrowserAnswer] = [.deny, .allowOnce]
        if card.allowConversation != nil { answers.append(.allowConversation) }
        return answers
    }

    /// Allow in a notification: low risk only. A request without a risk level counts as high.
    public static func canAllowFromNotification(_ request: ApprovalRequest, canControl: Bool) -> Bool {
        request.risk == .low && answers(for: request, canControl: canControl, supportsAlwaysAllow: false).contains(.allowOnce)
    }

    /// Why there is no Allow button, in words for the card.
    public static func note(for request: ApprovalRequest, canControl: Bool) -> String? {
        if !canControl { return "This phone can read, not answer." }
        if isAboutMoney(request) { return "Approve it on the computer. You can deny it here." }
        if request.needsDesktop { return "Allow this one on the computer. You can still deny it here." }
        if request.isCut { return "Allow once is off: read it all on the computer. You can deny it here." }
        return request.desktopOnly ? "Only the computer can allow this one. You can deny it here." : nil
    }
}
