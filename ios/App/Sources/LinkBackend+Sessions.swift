import Foundation
import ZptahUI
import ZptahWire

/// The session list's actions over the real link.
extension LinkBackend: SessionsBackend {
    /// Files, changes, git and moving to the cloud come with phase 4; the desktop has no list of allowed actions.
    var offersProjectPages: Bool { false }
    func changes(of session: SessionSummary) -> String? { nil }
    func allowedActionCount(of session: SessionSummary) -> Int? { nil }
    func hourlyPrice(of session: SessionSummary) -> String? { nil }

    func newSessionOptions(projectId: String) async throws -> NewSessionOptions {
        var options = NewSessionOptions()
        options.catalog = Wire.catalog(try await ask("models.list", ["projectId": projectId]))
        // The session can start without these two, so a computer that does not answer them hides their choices.
        options.worktrees = (try? await ask("project.worktrees", ["projectId": projectId])).map(Wire.worktrees) ?? []
        do {
            options.cloud = Wire.cloudOptions(try await ask("cloud.startOptions", ["projectId": projectId]))
        } catch let refused as SendRefused {
            options.cloudOff = refused.code == "forbidden" || refused.code == "denied"
        } catch {}
        return options
    }

    func start(_ draft: NewSessionDraft) async throws -> ChatRef? {
        let reply = try await ask("session.start", Wire.startParams(draft))
        await refresh()
        return (reply["sessionId"] as? String).map { ChatRef(.session, id: $0, title: store.sessions.first { s in s.id == reply["sessionId"] as? String }?.title ?? "Session") }
    }

    func rename(_ session: SessionSummary, to title: String) async throws {
        try await change("session.rename", ["conversationId": session.id, "title": title])
    }

    func move(_ session: SessionSummary, to folder: SessionFolder?) async throws {
        try await change("folder.move", ["projectId": session.projectId, "conversationId": session.id, "folderId": folder?.id ?? NSNull()])
    }

    func createFolder(_ name: String, with session: SessionSummary) async throws {
        try await change("folder.create", ["projectId": session.projectId, "conversationIds": [session.id], "name": name])
    }

    func rename(_ folder: SessionFolder, to name: String) async throws {
        try await change("folder.rename", ["projectId": folder.projectId, "folderId": folder.id, "name": name])
    }

    func ungroup(_ folder: SessionFolder) async throws {
        try await change("folder.delete", ["projectId": folder.projectId, "folderId": folder.id])
    }

    func archive(_ session: SessionSummary, stopInstance: Bool?) async throws {
        var params: [String: Any] = ["conversationId": session.id]
        if let stopInstance { params["cloud"] = stopInstance ? "stop" : "keep" }
        try await change("session.archive", params)
        forget(session)
    }

    func delete(_ session: SessionSummary) async throws {
        try await change("session.delete", ["conversationId": session.id])
        forget(session)
    }

    func loadOlder(_ project: ProjectSummary) async {
        var page = store.olderSessions[project.id] ?? OlderSessions()
        guard !page.loading else { return }
        page.loading = true
        page.failed = false
        store.olderSessions[project.id] = page
        do {
            let reply = Wire.sessionPage(try await ask("sessions.list", ["projectId": project.id, "offset": page.offset, "limit": 30]), project: project)
            let known = Set(page.sessions.map(\.id))
            page.sessions += reply.sessions.filter { !known.contains($0.id) }
            page.offset += reply.count
            page.hasMore = reply.hasMore && reply.count > 0
        } catch {
            page.failed = true
        }
        page.loading = false
        store.olderSessions[project.id] = page
    }

    private func forget(_ session: SessionSummary) {
        for id in store.olderSessions.keys { store.olderSessions[id]?.sessions.removeAll { $0.id == session.id } }
    }

    private func change(_ method: String, _ params: [String: Any]) async throws {
        _ = try await ask(method, params)
        await refresh()
    }

    /// A refusal keeps its code, and reads as the computer's own sentence.
    private func ask(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        do {
            return try await model.request(method, params)
        } catch LinkError.Desktop(let message, let code, _) {
            throw SendRefused(code: code ?? "", message: message)
        }
    }
}
