import Foundation
import ZptahUI

/// Starting a session and paging the list (web/protocol/src/methods.ts).
public extension Wire {
    /// The reply of `sessions.list`, and whether there is more.
    static func sessionPage(_ json: Object, project: ProjectSummary) -> (sessions: [SessionSummary], count: Int, hasMore: Bool) {
        let cards = objects(json["sessions"])
        let sessions = cards.filter { $0["monoId"] == nil || $0["monoId"] is NSNull }.compactMap { session($0, projects: [project.id: project.name]) }
        return (sessions, cards.count, json["hasMore"] as? Bool == true)
    }

    /// The reply of `project.worktrees`.
    static func worktrees(_ json: Object) -> [NewSessionOptions.Worktree] {
        objects(json["worktrees"]).compactMap { item in string(item["path"]).map { .init(path: $0, name: string(item["name"]) ?? $0) } }
    }

    /// The reply of `cloud.startOptions`.
    static func cloudOptions(_ json: Object) -> NewSessionOptions.Cloud {
        func choices(_ value: Any?) -> [ModelCatalog.Choice] {
            objects(value).compactMap { item in
                (string(item["id"]) ?? string(item["name"])).map { ModelCatalog.Choice(id: $0, label: string(item["name"]) ?? $0) }
            }
        }
        return .init(
            kinds: objects(json["backends"]).compactMap { item in
                // Only the two kinds a session can be started in.
                guard let kind = string(item["kind"]), kind == "sandbox" || kind == "codespace" else { return nil }
                return .init(kind, ready: item["ready"] as? Bool == true)
            },
            branches: json["branches"] as? [String] ?? [], machines: choices(json["machines"]), sizes: choices(json["sizes"])
        )
    }

    /// The params of `session.start`: only what was chosen.
    static func startParams(_ draft: NewSessionDraft) -> Object {
        var params: Object = ["projectId": draft.projectId, "text": draft.text]
        if !draft.attachments.isEmpty {
            params["attachments"] = draft.attachments.map { ["name": String($0.name.prefix(255)), "mimeType": $0.mimeType, "data": $0.data.base64EncodedString()] }
        }
        if let harness = draft.harness, !harness.isEmpty { params["harness"] = harness }
        if let model = draft.model { params["model"] = model }
        if !draft.settings.isEmpty { params["modelSettings"] = draft.settings }
        // A phone never starts a session with full access.
        if let access = draft.access, access != "full-access" { params["runtimeMode"] = access }
        if let account = draft.account { params["providerAccountId"] = account }
        if let cloud = draft.cloud {
            var target: Object = ["kind": cloud.kind]
            for (key, value) in [("instance", cloud.instance), ("branch", cloud.branch), ("machine", cloud.machine), ("size", cloud.size)] {
                if let value { target[key] = value }
            }
            params["target"] = target
        } else {
            switch draft.workspace {
            case .folder: break
            case .newWorktree: params["workspaceMode"] = "worktree"
            case .worktree(let path): params["worktreePath"] = path
            }
        }
        return params
    }
}
