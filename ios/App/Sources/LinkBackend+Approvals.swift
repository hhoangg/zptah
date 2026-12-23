import Foundation
import ZptahUI
import ZptahWire

/// Browser cards and timed questions over the real link.
extension LinkBackend: ApprovalsBackend {
    /// `mono.browserApprovals` every few seconds while the Mono is open, as the web app reads it.
    func pollCards(_ chat: ChatStore, _ open: OpenChat) {
        let ref = chat.ref
        open.cardPoll = Task { [weak self, weak chat, weak open] in
            while !Task.isCancelled {
                var wait = 3.0
                do {
                    guard let self, self.model.confirmed else { throw LinkError.NotReady }
                    let asker = self.store.monos.first { $0.id == ref.id }?.name ?? ref.title
                    let reply = Wire.browserApprovals(try await self.model.request("mono.browserApprovals", ["monoId": ref.id]), chat: ref, asker: asker)
                    guard !Task.isCancelled, let chat, let open else { return }
                    if self.store.browserApprovals != reply.remoteApprovals { self.store.browserApprovals = reply.remoteApprovals }
                    for card in reply.cards { self.store.stillWaits(card) }
                    if open.cards != reply.cards {
                        open.cards = reply.cards
                        self.show(chat)
                    }
                } catch {
                    // An older computer has no such method, or the link is down: try again later.
                    wait = 15
                }
                try? await Task.sleep(for: .seconds(wait))
            }
        }
    }

    func answer(_ card: BrowserApproval, with answer: ApprovalPolicy.BrowserAnswer) async throws {
        let decision = switch answer {
        case .deny: "deny"
        case .allowOnce: "allowOnce"
        case .allowConversation: "allowConversation"
        }
        do {
            _ = try await model.request("mono.answerBrowserApproval", ["monoId": card.chat.id, "approvalId": card.id, "decision": decision])
        } catch {
            throw Self.refusal(error)
        }
        for open in chats.values where open.cards.contains(where: { $0.id == card.id }) {
            open.cards.removeAll { $0.id == card.id }
            if let chat = open.store { show(chat) }
        }
    }

    func keepOpen(_ question: QuestionRequest, in chat: ChatStore) async throws {
        guard let requestId = Int(question.id) else { return }
        let conversationId = chat.ref.kind == .mono ? "mono:\(chat.ref.id)" : chat.ref.id
        _ = try await model.request("session.keepQuestionOpen", ["conversationId": conversationId, "requestId": requestId])
    }
}
