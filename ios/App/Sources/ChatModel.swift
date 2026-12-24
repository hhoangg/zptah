import Combine
import Foundation
import ZptahUI

struct TurnItem: Identifiable {
    let id: String
    let type: String
    let text: String?
}

struct Turn: Identifiable {
    let id: String
    let items: [TurnItem]
    /// The turn as the desktop sent it, for `Wire.chat`.
    let json: [String: Any]

    init?(_ json: [String: Any]) {
        guard let id = json["id"] as? String else { return nil }
        self.id = id
        self.json = json
        let raw = json["items"] as? [[String: Any]] ?? []
        items = raw.enumerated().map { index, item in
            TurnItem(id: item["id"] as? String ?? "\(id)-\(index)", type: item["type"] as? String ?? "", text: transcriptItemText(itemJson: JSON.text(item)))
        }
    }
}

struct Approval: Identifiable {
    let id: String // requestId
    let label: String
    let detail: String
    /// Whether "Allow once" is offered (`approval_can_allow` in the core). Deny always is.
    var canAllow: Bool
    /// The desktop cut the text.
    var truncated = false
    /// The optional `risk` field, as sent.
    var risk: String?
}

struct QuestionPrompt {
    struct Question: Identifiable {
        let id: String
        let header: String?
        let prompt: String
        let multiSelect: Bool
        let allowCustom: Bool
        let options: [(id: String, label: String, detail: String?)]
    }

    let requestId: Int
    let title: String?
    let questions: [Question]
    /// When the agent carries on without an answer, in milliseconds since 1970.
    let autoResolveAt: Double?

    init?(_ json: [String: Any]) {
        guard let requestId = json["requestId"] as? Int else { return nil }
        self.requestId = requestId
        title = json["title"] as? String
        autoResolveAt = (json["autoResolveAt"] as? NSNumber)?.doubleValue
        questions = (json["questions"] as? [[String: Any]] ?? []).compactMap { q in
            guard let id = q["id"] as? String, let prompt = q["prompt"] as? String else { return nil }
            let options = (q["options"] as? [[String: Any]] ?? []).compactMap { o -> (String, String, String?)? in
                guard let oid = o["id"] as? String, let label = o["label"] as? String else { return nil }
                return (oid, label, (o["description"] as? String).flatMap { $0.isEmpty ? nil : $0 })
            }
            return Question(id: id, header: q["header"] as? String, prompt: prompt, multiSelect: q["multiSelect"] as? Bool ?? false, allowCustom: q["allowCustom"] as? Bool ?? false, options: options)
        }
    }
}

/// One open conversation (a session or a Mono): a live watch, the transcript, and its controls.
@MainActor
final class ChatModel: ObservableObject {
    let target: ChatTarget
    private weak var app: AppModel?
    private let transcript = Transcript()
    private var rid: UInt32?
    private var reopener: WatchReopener?
    private var linkUpdates: AnyCancellable?
    /// The chat is on screen; a watch that opens after `stop()` is stopped again.
    private var wanted = false
    private var opening = false
    /// Requests the desktop answered `needs_desktop` to: Allow stays off for them.
    private var desktopOnly: Set<String> = []

    @Published var turns: [Turn] = []
    /// The turns paged in above those.
    @Published var earlier = EarlierTurns()
    /// Counts the lists of approvals received, to tell a request that still waits from one not heard of since.
    private(set) var approvalLists = 0
    /// A first frame arrived: no turns then means an empty chat.
    @Published var loaded = false
    @Published var busy = false
    /// The computer has turns before the ones watched.
    /// `usageLimit` and `cloud` of the watch, as sent.
    @Published var usageLimit: [String: Any]?
    @Published var cloud: [String: Any]?
    @Published var older = false
    @Published var approvals: [Approval] = []
    @Published var question: QuestionPrompt?
    @Published var error: String?
    /// The computer will not show this conversation: it is not watched again.
    @Published var unavailable: ChatStore.Unavailable?
    @Published var sending = false

    init(target: ChatTarget, app: AppModel) {
        self.target = target
        self.app = app
        let reopener = WatchReopener(isConfirmed: { [weak app] in app?.confirmed == true }, open: { [weak self] in self?.start() })
        self.reopener = reopener
        linkUpdates = app.$linkStatus.sink { status in
            if case .confirmed = status { MainActor.assumeIsolated { reopener.linkConfirmed() } }
        }
    }

    func start() {
        wanted = true
        guard rid == nil, !opening, let app else { return }
        opening = true
        Task {
            do {
                transcript.reset()
                try await app.watch(conversationId: target.conversationId, tail: 40, from: earlier.first ?? turns.first?.id, opened: { [weak self] new in
                    guard let self else { return false }
                    self.opening = false
                    guard self.wanted else { return false }
                    self.rid = new
                    self.error = nil
                    return true
                }, handler: { [weak self] frame, closed in
                    guard let self else { return }
                    if let frame { self.apply(frame) } else { self.closed(closed) }
                })
            } catch LinkError.Desktop(_, let code, _) where code == "not_found" || code == "not_selected" {
                opening = false
                unavailable = code == "not_selected" ? .notSelected : .notAvailable
                self.error = nil
            } catch {
                opening = false
                guard wanted else { return }
                self.error = error.localizedDescription
                reopener?.watchEnded()
            }
        }
    }

    func stop() {
        wanted = false
        reopener?.cancel()
        if let rid { app?.stopWatch(rid) }
        rid = nil
    }

    private func apply(_ frame: String) {
        loaded = true
        guard let update = transcript.apply(frameJson: frame) else {
            // A frame named a turn this client never got: watch again from a fresh snapshot.
            if let rid { app?.stopWatch(rid) }
            rid = nil
            start()
            return
        }
        turns = JSON.array(update.turnsJson).compactMap(Turn.init)
        earlier.watch(turns.map(\.id))
        if let busy = update.busy { self.busy = busy }
        if let older = update.older { self.older = older }
        if let limit = update.usageLimitJson.map(JSON.object) { usageLimit = limit.isEmpty ? nil : limit }
        if let field = update.cloudJson.map(JSON.object) { cloud = field.isEmpty ? nil : field }
        if let q = update.questionJson { question = JSON.object(q).isEmpty ? nil : QuestionPrompt(JSON.object(q)) }
        if let a = update.approvalsJson {
            approvalLists += 1
            approvals = JSON.array(a).compactMap { item in
                guard let id = item["requestId"] as? String else { return nil }
                let canAllow = !desktopOnly.contains(id) && approvalCanAllow(approvalJson: JSON.text(item))
                return Approval(id: id, label: item["label"] as? String ?? "Approval", detail: item["detail"] as? String ?? "", canAllow: canAllow, truncated: item["truncated"] as? Bool == true, risk: item["risk"] as? String)
            }
        }
        error = update.error
    }

    private func closed(_ reason: String?) {
        rid = nil
        if let reason, reason != "closed" { error = reason }
        reopener?.watchEnded()
    }

    func send(_ text: String) async -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let app else { return false }
        sending = true
        defer { sending = false }
        do {
            _ = try await app.request("conversation.send", ["conversationId": target.conversationId, "text": trimmed])
            return true
        } catch {
            self.error = describe(error)
            return false
        }
    }

    /// Throws what to say when the computer did not confirm it. `error` is only about the watch: the next frame sets it.
    func cancel() async throws {
        do { _ = try await app?.request("session.cancel", ["conversationId": target.conversationId]) } catch { throw failure(error) }
    }

    /// The desktop takes this Allow only on the computer.
    func requireDesktop(_ id: String) {
        desktopOnly.insert(id)
        if let index = approvals.firstIndex(where: { $0.id == id }) { approvals[index].canAllow = false }
    }

    func answer(_ approval: Approval, allow: Bool) async {
        do {
            try await app?.answerApproval(conversationId: target.conversationId, requestId: approval.id, allow: allow)
            approvals.removeAll { $0.id == approval.id }
        } catch {
            if case LinkError.Desktop(_, let code, _) = error, code == "needs_desktop" {
                desktopOnly.insert(approval.id)
                if let index = approvals.firstIndex(where: { $0.id == approval.id }) { approvals[index].canAllow = false }
            }
            self.error = describe(error)
        }
    }

    func answer(question: QuestionPrompt, choices: [String: [String]], custom: [String: String]) async throws {
        var reply: [String: Any] = ["kind": "answered", "answers": choices]
        let filled = custom.filter { !$0.value.trimmingCharacters(in: .whitespaces).isEmpty }
        if !filled.isEmpty { reply["custom"] = filled }
        do {
            try await app?.answerQuestion(conversationId: target.conversationId, requestId: question.requestId, reply: reply)
            self.question = nil
        } catch { throw failure(error) }
    }

    func skip(question: QuestionPrompt) async throws {
        do {
            try await app?.answerQuestion(conversationId: target.conversationId, requestId: question.requestId, reply: ["kind": "skipped"])
            self.question = nil
        } catch { throw failure(error) }
    }

    /// A lost reply keeps its code, so it is not taken for a refusal.
    private func failure(_ error: Error) -> Error {
        if let refused = LinkBackend.refusal(error) as? SendRefused, refused.code == "timeout" { return refused }
        return BackendError(describe(error))
    }

    private func describe(_ error: Error) -> String {
        if case LinkError.Desktop(let message, let code, _) = error {
            if code == "read_only" { return "This device is read only on the desktop" }
            if code == "needs_desktop" { return "Answer this one on the desktop. It cannot be allowed from here. You can still deny it." }
            if code == "wake_required" { return "The cloud instance is stopped. Wake it from the desktop or the web app." }
            return message
        }
        return error.localizedDescription
    }
}
