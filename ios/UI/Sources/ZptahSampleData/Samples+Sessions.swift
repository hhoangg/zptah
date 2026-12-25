import Foundation
import ZptahUI

/// The states of part 3.9, and what the sample computer does with a session.
extension SampleBackend {
    func showSessions(_ screen: String) -> Bool {
        let login = Samples.sessions[0]
        let notes = Samples.sessions[3]
        /// A chat under one of the sheets.
        func behind(_ session: SessionSummary, _ words: String, subtitle: String, sheet: SessionSheet) {
            openChat(session.chat) { chat in
                chat.subtitle = subtitle
                chat.items = [ChatItem(id: "ask", .user(words))]
            }
            store.sessionSheet = sheet
        }
        func list(_ sessions: [SessionSummary], folders: [SessionFolder] = []) {
            store.tab = .sessions
            store.sessions = sessions
            store.folders = folders
        }
        let words = "The login test fails about one run in five."
        let subtitle = "storefront · fix/login-timeout"
        switch screen {
        case "s14":
            list([])
            store.inbox = []
        case "s60", "s61":
            store.tab = .sessions
            store.sessionFilter.project = "storefront"
            store.drafts[ChatRef(.session, id: "new", title: "New session")] = "Use the new layout for the"
            sessionOptions = screen == "s61" ? .cloud : .worktree
            store.path = [.sessions(.new)]
        case "s63":
            behind(login, words, subtitle: subtitle, sheet: .actions(login))
        case "s64":
            store.folders = Samples.folders + [SessionFolder(id: "sample-release", name: "Release 2.4", sessionIds: ["sample-notes", "sample-reviews"], projectId: "p-storefront")]
            behind(login, words, subtitle: subtitle, sheet: .edit(login))
        case "s65":
            behind(notes, "Write the notes for 2.4", subtitle: "notes-app · Docker sandbox", sheet: .archive(notes))
        case "s190":
            behind(login, words, subtitle: subtitle, sheet: .delete(login))
        case "s191":
            behind(login, words, subtitle: subtitle, sheet: .archive(login))
        case "s192":
            var cart = Samples.sessions[2]
            cart.status = .done
            list([login, cart, Samples.sessions[5]])
            store.swipedSession = cart.id
        case "s193":
            store.tab = .sessions
            store.sessionFilter = SessionFilter(workingOnly: true, hiddenAgents: Set(Agents.all.map(\.id)).subtracting(["claude", "codex"]))
            store.sessionSheet = .filter
        case "s194":
            list(Samples.sessions.filter { $0.status != .working })
            store.sessionFilter = SessionFilter(project: "storefront", workingOnly: true)
        case "s195":
            var idle = Samples.session("long-cart", "Rework the empty cart and the checkout summary", "storefront", "feat/empty-cart-and-summary", .idle, 60 * 24)
            idle.at = Samples.ago(minutes: 60 * 24)
            let long = [
                Samples.session("long-plans", "Compare the plans of the three payment providers", "storefront-web-and-mobile", "main", .working, 2),
                Samples.session("long-dates", "Upgrade the date picker in every order form", "storefront", "chore/upgrade-date-picker", .needsYou, 4),
                Samples.session("long-reviews", "Collect the open reviews of the last release", "notes-app", "docs/collect-open-reviews", .done, 18),
                Samples.session("long-orders", "Import old orders from the previous shop", "infra", "data/import-orders-2024", .failed, 120),
                idle,
            ]
            let ids = long.map(\.id) + (6...24).map { "sample-folded-\($0)" }
            var quarter = SessionFolder(id: "sample-quarter", name: "Quarterly planning and everything around it", sessionIds: ids, projectId: "p-storefront")
            quarter.total = ids.count
            list(long, folders: [quarter])
            store.showsStateGallery = true
        case "s196":
            let folder = Samples.folders[0]
            var cart = Samples.sessions[2]
            cart.status = .working
            list([cart], folders: [folder])
            store.sessionSheet = .folder(folder)
        case "s197":
            store.showsStateGallery = true
            store.path = [.sessions(.unavailable)]
        default:
            return false
        }
        return true
    }
}

extension SampleBackend: SessionsBackend {
    /// What the New session page is offered.
    enum SessionOptions { case plain, worktree, cloud }

    public var offersProjectPages: Bool { true }
    public var offersCloudMove: Bool { true }
    public func changes(of session: SessionSummary) -> String? { "+43 −4" }
    public func allowedActionCount(of session: SessionSummary) -> Int? { 2 }
    public func hourlyPrice(of session: SessionSummary) -> String? { "about $0.36/hour" }

    public func newSessionOptions(projectId: String) async throws -> NewSessionOptions {
        var options = NewSessionOptions(
            worktrees: [.init(path: "/sample/storefront-cart", name: "storefront-cart")],
            catalog: ModelCatalog(
                models: [.init(id: "claude-sonnet", harness: "claude", name: "Sonnet 5.6", provider: "claude", effortKey: "effort", efforts: [.init(id: "medium", label: "Medium"), .init(id: "high", label: "High")])],
                accounts: [.init(id: "work", provider: "claude", label: "Work"), .init(id: "personal", provider: "claude", label: "Personal")],
                accessModes: [.init(id: "supervised", label: "Supervised"), .init(id: "auto", label: "Auto")],
                harness: "claude", model: "claude-sonnet", settings: ["effort": "high"], access: "auto", account: "work"
            ),
            cloud: .init(
                kinds: [.init("sandbox", ready: true, price: "About $0.36 per hour"), .init("codespace", ready: true, price: "About $0.18 per hour")],
                branches: ["main"], sizes: [.init(id: "medium", label: "4 cores, 8 GB")]
            )
        )
        // The settings page of the default model draws the composer's models.
        if screen == "s217" {
            var catalog = Samples.catalog(access: "supervised")
            catalog.accessModes = [
                .init(id: "supervised", label: "Supervised", hint: "Asks before commands and edits"),
                .init(id: "auto-accept-edits", label: "Auto-accept edits", hint: "Asks before other actions"),
                .init(id: "auto", label: "Auto", hint: "An AI reviewer decides"),
            ]
            options.catalog = catalog
        }
        if sessionOptions != .plain { options.presetNewWorktree = true }
        if sessionOptions == .cloud {
            options.presetNewWorktree = false
            options.presetCloud = CloudTarget(kind: "sandbox", size: "medium")
            options.presetPlaceSheet = true
        }
        return options
    }

    public func start(_ draft: NewSessionDraft) async throws -> ChatRef? {
        if sampleStartLost { throw SendRefused(code: "timeout") }
        if let sampleStartRefused { throw SendRefused(code: sampleStartRefused, message: "Not now") }
        let project = store.projectList.first { $0.id == draft.projectId }?.name ?? ""
        var session = SessionSummary(id: "sample-new-\(store.sessions.count)", title: String(draft.text.prefix(60)), project: project, place: draft.cloud == nil ? "main" : "cloud", status: .working, at: Self.now)
        session.projectId = draft.projectId
        store.sessions.insert(session, at: 0)
        return session.chat
    }

    public func rename(_ session: SessionSummary, to title: String) async throws { edit(session) { $0.title = title } }

    public func move(_ session: SessionSummary, to folder: SessionFolder?) async throws {
        for index in store.folders.indices {
            store.folders[index].sessionIds.removeAll { $0 == session.id }
            if store.folders[index].id == folder?.id { store.folders[index].sessionIds.append(session.id) }
        }
    }

    public func createFolder(_ name: String, with session: SessionSummary) async throws {
        try await move(session, to: nil)
        store.folders.append(SessionFolder(id: "sample-folder-\(store.folders.count)", name: name, sessionIds: [session.id], projectId: session.projectId))
    }

    public func rename(_ folder: SessionFolder, to name: String) async throws {
        if let at = store.folders.firstIndex(where: { $0.id == folder.id }) { store.folders[at].name = name }
    }

    public func ungroup(_ folder: SessionFolder) async throws { store.folders.removeAll { $0.id == folder.id } }
    public func archive(_ session: SessionSummary, stopInstance: Bool?) async throws {
        if !sampleArchiveRefused { store.sessions.removeAll { $0.id == session.id } }
    }
    public func delete(_ session: SessionSummary) async throws { store.sessions.removeAll { $0.id == session.id } }
    public func isListed(_ session: SessionSummary) async throws -> Bool? { store.sessions.contains { $0.id == session.id } }
    public func loadOlder(_ project: ProjectSummary) async { store.olderSessions[project.id] = OlderSessions(hasMore: false) }

    private func edit(_ session: SessionSummary, _ change: (inout SessionSummary) -> Void) {
        if let at = store.sessions.firstIndex(where: { $0.id == session.id }) { change(&store.sessions[at]) }
    }
}
