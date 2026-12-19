import Foundation

struct TurnItem: Identifiable {
    let id: String
    let type: String
    let text: String?
}

struct Turn: Identifiable {
    let id: String
    let items: [TurnItem]

    init?(_ json: [String: Any]) {
        guard let id = json["id"] as? String else { return nil }
        self.id = id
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
}

struct QuestionPrompt {
    struct Question: Identifiable {
        let id: String
        let header: String?
        let prompt: String
        let multiSelect: Bool
        let allowCustom: Bool
        let options: [(id: String, label: String)]
    }

    let requestId: Int
    let title: String?
    let questions: [Question]

    init?(_ json: [String: Any]) {
        guard let requestId = json["requestId"] as? Int else { return nil }
        self.requestId = requestId
        title = json["title"] as? String
        questions = (json["questions"] as? [[String: Any]] ?? []).compactMap { q in
            guard let id = q["id"] as? String, let prompt = q["prompt"] as? String else { return nil }
            let options = (q["options"] as? [[String: Any]] ?? []).compactMap { o -> (String, String)? in
                guard let oid = o["id"] as? String, let label = o["label"] as? String else { return nil }
                return (oid, label)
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
    private var reopenTask: Task<Void, Never>?

    @Published var turns: [Turn] = []
    @Published var busy = false
    @Published var approvals: [Approval] = []
    @Published var question: QuestionPrompt?
    @Published var error: String?
    @Published var sending = false

    init(target: ChatTarget, app: AppModel) {
        self.target = target
        self.app = app
    }

    func start() {
        guard rid == nil, let app else { return }
        Task {
            do {
                transcript.reset()
                rid = try await app.watch(conversationId: target.conversationId, tail: 40) { [weak self] frame, closed in
                    guard let self else { return }
                    if let frame { self.apply(frame) } else { self.closed(closed) }
                }
                error = nil
            } catch {
                self.error = error.localizedDescription
                scheduleReopen()
            }
        }
    }

    func stop() {
        reopenTask?.cancel()
        if let rid { app?.stopWatch(rid) }
        rid = nil
    }

    private func apply(_ frame: String) {
        guard let update = transcript.apply(frameJson: frame) else {
            // A frame named a turn this client never got: watch again from a fresh snapshot.
            if let rid { app?.stopWatch(rid) }
            rid = nil
            start()
            return
        }
        turns = JSON.array(update.turnsJson).compactMap(Turn.init)
        if let busy = update.busy { self.busy = busy }
        if let q = update.questionJson { question = JSON.object(q).isEmpty ? nil : QuestionPrompt(JSON.object(q)) }
        if let a = update.approvalsJson {
            approvals = JSON.array(a).compactMap { item in
                guard let id = item["requestId"] as? String else { return nil }
                return Approval(id: id, label: item["label"] as? String ?? "Approval", detail: item["detail"] as? String ?? "")
            }
        }
        error = update.error
    }

    private func closed(_ reason: String?) {
        rid = nil
        if let reason, reason != "closed" { error = reason }
        scheduleReopen()
    }

    /// Reopens the watch once the link is back (the Rust client reconnects on its own).
    private func scheduleReopen() {
        reopenTask?.cancel()
        reopenTask = Task { [weak self] in
            for _ in 0..<120 {
                try? await Task.sleep(nanoseconds: 2_000_000_000)
                guard let self, !Task.isCancelled else { return }
                if self.app?.confirmed == true { self.start(); return }
            }
        }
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

    func cancel() async {
        do { _ = try await app?.request("session.cancel", ["conversationId": target.conversationId]) } catch { self.error = describe(error) }
    }

    func answer(_ approval: Approval, allow: Bool) async {
        do {
            try await app?.answerApproval(conversationId: target.conversationId, requestId: approval.id, allow: allow)
            approvals.removeAll { $0.id == approval.id }
        } catch { self.error = describe(error) }
    }

    func answer(question: QuestionPrompt, choices: [String: [String]], custom: [String: String]) async {
        var reply: [String: Any] = ["kind": "answered", "answers": choices]
        let filled = custom.filter { !$0.value.trimmingCharacters(in: .whitespaces).isEmpty }
        if !filled.isEmpty { reply["custom"] = filled }
        do {
            try await app?.answerQuestion(conversationId: target.conversationId, requestId: question.requestId, reply: reply)
            self.question = nil
        } catch { self.error = describe(error) }
    }

    func skip(question: QuestionPrompt) async {
        do {
            try await app?.answerQuestion(conversationId: target.conversationId, requestId: question.requestId, reply: ["kind": "skipped"])
            self.question = nil
        } catch { self.error = describe(error) }
    }

    private func describe(_ error: Error) -> String {
        if case LinkError.Desktop(let message, let code, _) = error {
            if code == "read_only" { return "This device is read only on the desktop" }
            if code == "wake_required" { return "The cloud instance is stopped. Wake it from the desktop or the web app." }
            return message
        }
        return error.localizedDescription
    }
}
