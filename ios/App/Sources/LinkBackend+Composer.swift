import Foundation
import ZptahUI
import ZptahWire

/// Attachments, models, commands and limits over the real link.
extension LinkBackend: ComposerBackend {
    /// Asking for control is done on the computer or the web app; the phone only says so.
    var canRequestControl: Bool { false }
    func requestControl() async throws { throw BackendError("Give this phone control on the computer") }
    var canAddToFolder: Bool { store.computer.canControl && store.computer.status == .online }

    func send(_ message: OutgoingMessage, to chat: ChatStore) async throws {
        var params: [String: Any] = ["text": message.text]
        if !message.attachments.isEmpty {
            params["attachments"] = message.attachments.map { ["name": String($0.name.prefix(255)), "mimeType": $0.mimeType, "data": $0.data.base64EncodedString()] }
        }
        if message.wake { params["wake"] = true }
        _ = try await request("conversation.send", chat, params)
        if chat.ref.kind == .session {
            model.turnStarted(sessionId: chat.ref.id, title: chat.ref.title, project: store.sessions.first { $0.id == chat.ref.id }.map(\.project))
        }
    }

    func loadCatalog(_ chat: ChatStore) async throws {
        guard let catalog = Wire.catalog(try await request("models.list", chat)) else { throw BackendError("\(store.computer.name) sent no models") }
        chat.catalog = catalog
        show(chat)
    }

    func loadUsage(_ chat: ChatStore) async throws {
        guard let catalog = chat.catalog, let provider = catalog.usableAccounts.first?.provider, ["claude", "codex"].contains(provider) else { return }
        chat.usage = Wire.usage(try await request("accounts.usage", nil, ["provider": provider]))
    }

    func configure(_ change: SessionChange, in chat: ChatStore) async throws {
        var params: [String: Any] = [:]
        switch change {
        case .model(let id, let harness): params = ["model": id, "harness": harness]
        case .setting(let key, let value):
            var settings = chat.catalog?.settings ?? [:]
            settings[key] = value
            params = ["modelSettings": settings]
        case .access(let mode):
            // A phone never sets full access.
            guard mode != "full-access" else { throw BackendError("Full access is set on the computer") }
            params = ["runtimeMode": mode]
        case .account(let id): params = ["providerAccountId": id, "switchAccount": true]
        case .compactWindow(let window): params = ["compactWindow": window]
        }
        let reply = try await request("session.configure", chat, params)
        if case .account = change, chat.ref.kind == .session, let next = reply["sessionId"] as? String, next != chat.ref.id {
            store.open(ChatRef(.session, id: next, title: chat.ref.title))
            return
        }
        if case .compactWindow(let window) = change { chat.context?.compactWindow = window }
        try await loadCatalog(chat)
    }

    func commands(for chat: ChatStore) async throws -> [SlashItem] {
        Wire.commands(try await request("commands.list", chat))
    }

    func run(_ command: String, enabled: Bool?, text: String?, in chat: ChatStore) async throws -> String? {
        var params: [String: Any] = ["command": command]
        if let enabled { params["enabled"] = enabled }
        if let text { params["text"] = text }
        return try await request("commands.run", chat, params)["message"] as? String
    }

    func handoff(_ chat: ChatStore) async throws -> ChatRef {
        guard let id = try await request("sessions.handoff", chat)["sessionId"] as? String else { throw BackendError("No session was started") }
        return ChatRef(.session, id: id, title: chat.ref.title)
    }

    func resumeUsage(_ chat: ChatStore, atReset: Bool, enabled: Bool, wake: Bool) async throws {
        guard let limit = chat.usageLimit else { throw BackendError("The limit is already gone") }
        var params: [String: Any] = ["token": limit.token]
        if atReset { params["enabled"] = enabled }
        if wake { params["wake"] = true }
        _ = try await request(atReset ? "session.resumeUsageAtReset" : "session.resumeUsage", chat, params)
    }

    /// One request, about `chat` when there is one. What the computer refuses keeps its code.
    private func request(_ method: String, _ chat: ChatStore?, _ params: [String: Any] = [:]) async throws -> [String: Any] {
        var params = params
        if let chat { params["conversationId"] = ChatTarget(kind: chat.ref.kind == .mono ? "mono" : "session", id: chat.ref.id, title: "").conversationId }
        do {
            return try await model.request(method, params)
        } catch {
            throw Self.refusal(error)
        }
    }
}
