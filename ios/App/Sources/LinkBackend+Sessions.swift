import Foundation
import ZptahUI
import ZptahWire

/// The session list's actions over the real link.
extension LinkBackend: SessionsBackend {
    /// The desktop has no list of allowed actions.
    var offersProjectPages: Bool { true }
    var offersCloudMove: Bool { canMoveSessions }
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
        return (reply["sessionId"] as? String).map { id in
            let session = store.sessions.first { $0.id == id }
            model.turnStarted(sessionId: id, title: session?.title ?? "Session", project: session.map(\.project))
            return ChatRef(.session, id: id, title: session?.title ?? "Session")
        }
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
        // A cloud archive happens after this answer, or not at all: the row stays until the computer drops it.
        if stopInstance == nil { forget(session) }
    }

    /// Read page by page, since an older session is not in the workspace list. `nil` when it was not found either way.
    func isListed(_ session: SessionSummary) async throws -> Bool? {
        var offset = 0
        for _ in 0..<10 {
            let reply = try await ask("sessions.list", ["projectId": session.projectId, "offset": offset, "limit": 100])
            let cards = reply["sessions"] as? [[String: Any]] ?? []
            if cards.contains(where: { $0["id"] as? String == session.id }) { return true }
            guard reply["hasMore"] as? Bool == true, !cards.isEmpty else {
                forget(session)
                await refresh()
                return false
            }
            offset += cards.count
        }
        return nil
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
}
