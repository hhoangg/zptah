import Foundation
import ZptahUI
import ZptahWire

/// Part 3.4 over the link: earlier turns, documents, files and visuals.
extension LinkBackend: TranscriptBackend {
    /// The most of a file the phone takes. Larger ones stay on the computer.
    private static let maxFile = 8 * 1024 * 1024

    func loadOlder(_ chat: ChatStore) async {
        guard let open = chats[ObjectIdentifier(chat)], let first = (open.older.first?["id"] as? String) ?? open.link.turns.first?.id else { return }
        do {
            let reply = try await model.request("conversation.older", ["conversationId": open.link.target.conversationId, "before": first, "limit": 20])
            let turns = reply["turns"] as? [[String: Any]] ?? []
            open.older = turns + open.older
            open.moreOlder = !turns.isEmpty && reply["older"] as? Bool == true
            show(chat)
        } catch {
            chat.error = error.localizedDescription
            chat.hasOlder = false
        }
    }

    func document(_ ref: DocumentRef) async throws -> DocumentContent {
        Wire.document(try await model.request("mono.document", ["documentId": ref.documentId]))
    }

    func file(_ ref: FileRef, asset: String?) async throws -> FileContent {
        let target = ChatTarget(kind: ref.chat.kind == .mono ? "mono" : "session", id: ref.chat.id, title: ref.chat.title)
        var params: [String: Any] = ["conversationId": target.conversationId, "path": ref.path]
        if let asset { params["asset"] = asset }
        var data = Data()
        var offset = 0
        while true {
            params["offset"] = offset
            let reply = try await model.request("chat.mentionedFile", params)
            let size = (reply["size"] as? NSNumber)?.intValue ?? 0
            if size > Self.maxFile { throw BackendError("This file is too large for the phone (\(Format.bytes(size))).") }
            let part = reply["data"] as? String ?? ""
            switch reply["encoding"] as? String {
            case "base64": data.append(Data(base64Encoded: part) ?? Data())
            case "utf8": data.append(Data(part.utf8))
            default: throw BackendError("The computer does not send this file to a phone.")
            }
            if data.count > Self.maxFile { throw BackendError("This file is too large for the phone.") }
            guard let next = (reply["nextOffset"] as? NSNumber)?.intValue, next > offset else {
                let kind: FileContent.Kind = switch reply["kind"] as? String {
                case "image": .image
                case "html": .html
                case "markdown": .markdown
                case "text": .text
                default: .binary
                }
                return FileContent(kind: kind, data: data, size: size, assets: reply["assets"] as? [String] ?? [])
            }
            offset = next
        }
    }

    func dispatch(_ handler: String, _ value: VisualValue, on visual: VisualCard, in chat: ChatStore) async throws {
        guard let open = chats[ObjectIdentifier(chat)], let documentId = visual.documentId else { throw BackendError("Use this one on the computer") }
        let wire: Any = switch value {
        case .none: NSNull()
        case .bool(let on): on
        case .number(let number): number
        case .text(let text): text
        }
        do {
            let reply = try await model.request("visual.dispatch", [
                "conversationId": open.link.target.conversationId, "turnId": visual.turnId, "itemId": visual.itemId,
                "documentId": documentId, "handler": handler, "value": wire,
            ])
            guard let tree = Wire.visual(reply["tree"]) else { return }
            if let at = chat.items.firstIndex(where: { if case .visual(let card) = $0.content { card.itemId == visual.itemId && card.turnId == visual.turnId } else { false } }) {
                var card = visual
                card.tree = tree
                // Kept until the computer sends the turn again.
                chat.items[at] = ChatItem(id: chat.items[at].id, .visual(card))
            }
        } catch {
            if case LinkError.Desktop(_, let code, _) = error, code == "rate_limited" || code == "busy" {
                chat.throttled = true
                return
            }
            throw error
        }
    }
}
