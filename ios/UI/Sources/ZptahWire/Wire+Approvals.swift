import Foundation
import ZptahUI

extension Wire {
    public struct BrowserCards {
        public var cards: [BrowserApproval]
        /// False when the computer's "Remote approvals" toggle is off: the cards can be read, not answered.
        public var remoteApprovals: Bool
    }

    /// The words of a button, with hidden characters marked.
    private static func label(_ value: Any?) -> String? { string(value).flatMap { $0.isEmpty ? nil : HiddenText.line($0) } }

    /// `mono.browserApprovals`. A card that does not say it is `answerable` is not: in doubt, Deny only.
    public static func browserApprovals(_ json: Object, chat: ChatRef, asker: String) -> BrowserCards {
        var cards: [BrowserApproval] = objects(json["cards"]).compactMap { card in
            guard let id = string(card["id"]), let headline = string(card["headline"]) else { return nil }
            var result = BrowserApproval(
                id: id, chat: chat, asker: asker, site: string(card["site"]) ?? "", headline: headline,
                lines: card["lines"] as? [String] ?? [], purpose: string(card["purpose"]).flatMap { $0.isEmpty ? nil : $0 },
                categories: card["categories"] as? [String] ?? [],
                allowOnce: label(card["allowOnce"]) ?? "Allow once", allowConversation: label(card["allowConversation"]),
                deny: label(card["deny"]) ?? "Deny", answerable: card["answerable"] as? Bool == true,
                readOnlyReason: string(card["readOnlyReason"]), risk: ApprovalRequest.Risk.wire(card["risk"]) ?? .high
            )
            result.waitingBehind = 0
            return result
        }
        if cards.count > 1 { cards[0].waitingBehind = cards.count - 1 }
        return BrowserCards(cards: cards, remoteApprovals: json["remoteApprovals"] as? Bool == true)
    }
}
