import Foundation
import ZptahUI
import ZptahWire

/// The Mono pages over the real link.
extension LinkBackend: MonosBackend {
    /// Passkeys need the Associated Domains entitlement of the paid Apple account, so nothing that needs a ticket is
    /// offered: no reset, no Full access, no raising of the browser.
    var canUsePasskey: Bool { false }
    var offersReset: Bool {
        (model.desktopState["capabilities"] as? [String])?.contains("monoReset") == true
    }

    func sessions(of mono: String) -> [SessionSummary] {
        guard let text = model.lastWorkspaceJson else { return [] }
        return Wire.monoSessions(JSON.object(text), mono: mono)
    }

    func details(of mono: String) async throws -> MonoDetails {
        var details = Wire.monoDetails(try await ask("mono.profile", ["monoId": mono]), now: Date())
        if let text = model.lastWorkspaceJson {
            let workspace = JSON.object(text)
            let entry = (workspace["monos"] as? [[String: Any]] ?? []).first { $0["id"] as? String == mono }
            details.projectIds = entry?["projectIds"] as? [String] ?? []
            details.subsessionsModel = (entry?["subsessions"] as? [String: Any])?["model"] as? String
        }
        // The task counts and the model are not in the profile; the page stands without them.
        if let board = try? await ask("mono.board", ["monoId": mono]) {
            let board = Wire.board(board)
            details.openTasks = board.open
            details.tasksNeedingYou = board.tasks.filter { $0.lane == .needsYou }.count
        }
        if let models = try? await ask("models.list", ["conversationId": "mono:\(mono)"]) { details.model = Wire.catalog(models)?.current?.name }
        let mine = sessions(of: mono)
        if !mine.isEmpty {
            let working = mine.filter { $0.status == .working }.count
            details.sessionsNote = working > 0 ? "\(working) working, \(mine.count - working) more" : Format.plural(mine.count, "session")
        }
        if let memory = try? await file(.memory, of: mono) {
            let facts = MemoryFact.parse(memory).count
            if facts > 0 { details.factCount = facts }
        }
        return details
    }

    func file(_ file: MonoFile, of mono: String) async throws -> String {
        try await ask("mono.file", ["monoId": mono, "file": file.rawValue])["text"] as? String ?? ""
    }

    func run(action: String, of mono: String) async throws {
        _ = try await ask("mono.runAction", ["monoId": mono, "actionId": action])
    }

    func board(of mono: String) async throws -> MonoBoard {
        Wire.board(try await ask("mono.board", ["monoId": mono]))
    }

    func change(_ change: MonoTaskChange, task: String, of mono: String) async throws -> MonoBoard {
        var params: [String: Any] = ["monoId": mono, "id": task]
        switch change {
        case .done: params["action"] = "done"
        case .reopen: params["action"] = "reopen"
        case .delete: params["action"] = "delete"
        case .priority(let priority):
            params["action"] = "priority"
            params["priority"] = priority.rawValue
        case .note(let body):
            params["action"] = "note"
            params["body"] = body
        }
        return Wire.board(try await ask("mono.boardUpdate", params))
    }

    func log(of mono: String, kind: String?, outcome: String?, before: Int?) async throws -> MonoLogPage {
        var params: [String: Any] = ["monoId": mono, "limit": 50]
        if let kind { params["class"] = kind }
        if let outcome { params["outcome"] = outcome }
        if let before { params["before"] = before }
        return Wire.log(try await ask("mono.actionLog", params), now: Date())
    }

    func createMono(name: String, look: MonoLook, projects: [String]) async throws -> ChatRef {
        guard let id = try await ask("mono.create", [:])["monoId"] as? String else { throw BackendError("No Mono was created") }
        // The Mono exists from here on: a failed change is reported in its chat's place, never by creating another.
        do {
            var params = Wire.updateParams(.name(name)).merging(Wire.updateParams(.look(look))) { $1 }
            params["monoId"] = id
            if let first = projects.first { params["addProject"] = first }
            _ = try await ask("mono.update", params)
            for project in projects.dropFirst() { try await update(.addProject(project), mono: id) }
        } catch {
            store.toast = "Created, but not everything was saved: \(error.localizedDescription)"
        }
        await refresh()
        return ChatRef(.mono, id: id, title: name)
    }

    func update(_ change: MonoChange, mono: String) async throws {
        var params = Wire.updateParams(change)
        params["monoId"] = mono
        _ = try await ask("mono.update", params)
        await refresh()
    }

    func browser(of mono: String) async throws -> MonoBrowser {
        let reply = try await ask("mono.browserSettings", ["monoId": mono])
        let activity = ((try? await ask("mono.profile", ["monoId": mono]))?["browser"] as? [String: Any])?["activity"] as? [[String: Any]]
        guard let browser = Wire.browser(reply, activity: activity ?? []) else { throw BackendError("\(store.computer.name) sent no browser settings") }
        return browser
    }

    func change(_ change: MonoBrowserChange, browserOf mono: String) async throws -> MonoBrowser {
        // Without a passkey only what takes something away is sent; the computer checks this itself too.
        guard !change.raises(try await browser(of: mono)) else { throw BackendError("This needs your passkey. Change it on the computer.") }
        var params = Wire.browserParams(change)
        params["monoId"] = mono
        _ = try await ask("mono.browserUpdate", params)
        return try await browser(of: mono)
    }

    func reset(mono: String, deleteFiles: Bool) async throws {
        throw BackendError("Resetting needs your passkey. Reset it on the computer.")
    }

    func turnOnFullAccess(mono: String) async throws {
        throw BackendError("Full access needs your passkey. Turn it on at the computer.")
    }

    /// A refusal keeps its code, and reads as the computer's own sentence.
    func ask(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        do {
            return try await model.request(method, params)
        } catch LinkError.Desktop(let message, let code, _) {
            throw SendRefused(code: code ?? "", message: message)
        }
    }
}
