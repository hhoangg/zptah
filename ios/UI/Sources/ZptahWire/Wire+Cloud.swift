import Foundation
import ZptahUI

/// Cloud instances, a session's `cloud` field and the cloud settings (web/protocol/src/methods.ts and watch.ts).
public extension Wire {
    /// The reply of `cloud.instances`.
    static func cloudList(_ json: Object) -> CloudList {
        let instances = objects(json["instances"]).compactMap { item -> CloudInstance? in
            guard let kind = string(item["kind"]), let instance = string(item["instance"]) else { return nil }
            let sessions = objects(item["sessions"]).compactMap { session in
                string(session["sessionId"]).map { CloudInstance.Session(id: $0, title: string(session["title"]) ?? "A session", busy: session["busy"] as? Bool == true) }
            }
            return CloudInstance(
                kind: kind, instance: instance, name: string(item["displayName"]) ?? instance, state: state(item["state"]),
                lastUsedAt: date(item["lastUsedAt"]), sessions: sessions, pricePerHour: number(item["costEstimatePerHour"]),
                stopReport: string(item["stopReport"]).flatMap(StopReport.init)
            )
        }
        return CloudList(instances: instances, others: Int(number(json["otherCount"]) ?? 0), loading: json["loading"] as? Bool == true)
    }

    private static func state(_ value: Any?) -> CloudState { string(value).flatMap(CloudState.init) ?? .unknown }

    /// The `cloud` field of a watch frame. A step or state this app does not know is left out, never guessed.
    static func sessionCloud(_ json: Object) -> SessionCloud? {
        guard let kind = string(json["kind"]), kind == "sandbox" || kind == "codespace" else { return nil }
        var cloud = SessionCloud(kind: kind, instance: string(json["instance"]) ?? "", state: state(json["state"]))
        if let startup = json["startup"] as? Object {
            let sent = Dictionary(objects(startup["steps"]).compactMap { step in string(step["id"]).map { ($0, step) } }, uniquingKeysWith: { first, _ in first })
            cloud.startup = SessionCloud.startupSteps.compactMap { id, title in
                guard let step = sent[id], string(step["status"]) != "skipped" else { return nil }
                return CloudStep(id, title, status(step["status"]), time: duration(step))
            }
            cloud.startupError = string(startup["error"])
        }
        cloud.kept = json["kept"] as? Bool == true
        cloud.stopsAt = date((json["autoStop"] as? Object)?["at"])
        if let move = json["move"] as? Object, let current = string(move["step"]), let at = SessionCloud.moveSteps.firstIndex(where: { $0.0 == current }) {
            let now = status(move["status"])
            cloud.move = SessionCloud.moveSteps.enumerated().map { index, step in
                let status: CloudStep.Status = index < at ? .done : index == at ? now : .waiting
                return CloudStep(step.0, step.1, status, note: status == .failed ? "The reason is on the computer" : nil)
            }
        }
        return cloud
    }

    private static func status(_ value: Any?) -> CloudStep.Status {
        switch string(value) {
        case "running": .running
        case "done": .done
        case "failed": .failed
        default: .waiting
        }
    }

    private static func duration(_ step: Object) -> String? {
        guard let start = number(step["startedAt"]), let end = number(step["finishedAt"]) ?? (string(step["status"]) == "running" ? Date().timeIntervalSince1970 * 1000 : nil),
              end >= start else { return nil }
        let seconds = Int((end - start) / 1000)
        return seconds < 60 ? "\(seconds)s" : String(format: "%dm %02ds", seconds / 60, seconds % 60)
    }

    /// The reply of `cloudSettings.get` and `update`.
    static func cloudSettings(_ json: Object) -> CloudSettingsInfo? {
        guard let kit = json["copyClaudeSetup"] as? Object, let github = json["github"] as? Object else { return nil }
        let projects = objects(json["projects"]).compactMap { item -> CloudSettingsInfo.Project? in
            guard let id = string(item["projectId"]), let backend = string(item["defaultBackend"]) else { return nil }
            let codespace = item["codespace"] as? Object ?? [:]
            return .init(id: id, name: string(item["name"]) ?? "Project", backend: backend, machine: string(codespace["machine"]) ?? "",
                         idleMinutes: Int(number(codespace["idleTimeoutMinutes"]) ?? 30), branch: string(codespace["baseRef"]) ?? "",
                         devcontainer: string(codespace["devcontainerPath"]) ?? "", account: string(item["dockerAccount"]),
                         sandboxConfigured: item["sandboxConfigured"] as? Bool ?? true)
        }
        let accounts = objects(json["dockerAccounts"]).compactMap { item -> CloudSettingsInfo.Account? in
            guard let id = string(item["id"]) else { return nil }
            let used = (item["usedBy"] as? [String])?.count ?? 0
            let expires = date(item["expiresAt"]).map { ", expires \($0.formatted(.dateTime.month(.abbreviated).day()))" } ?? ""
            let works = string(item["status"]) == "valid"
            let label = works ? "Works\(expires)" : string(item["statusLabel"]) ?? "Not working"
            return .init(id: id, name: string(item["dockerId"]) ?? "Account", note: "\(label). \(used == 0 ? "Not used" : "Used by \(used)")", works: works)
        }
        let idle = json["codespaceIdleMinutes"] as? Object
        let low = Int(number(idle?["min"]) ?? 5)
        return CloudSettingsInfo(
            github: github["signedIn"] as? Bool == true ? string(github["user"]) ?? "" : nil,
            copySetup: kit["enabled"] as? Bool == true, copyInstructions: kit["instructions"] as? Bool == true,
            notice: string(kit["notice"]) ?? "", noticeAccepted: kit["noticeAccepted"] as? Bool == true,
            accounts: accounts, projects: projects, idleRange: low...max(low, Int(number(idle?["max"]) ?? 240)), scoped: json["scoped"] as? Bool == true
        )
    }

    /// The params of `cloudSettings.update`: the desktop refuses any key it does not know.
    static func cloudChange(_ change: CloudSettingsChange) -> Object {
        switch change {
        case .copySetup(let on, let acknowledge):
            var params: Object = ["copyClaudeSetup": on]
            if acknowledge { params["acknowledgeNotice"] = true }
            return params
        case .copyInstructions(let on):
            return ["copyInstructions": on]
        case .project(let project, let old):
            var params: Object = ["projectId": project.id]
            if project.backend != old.backend { params["defaultBackend"] = project.backend }
            if project.account != old.account { params["dockerAccount"] = project.account ?? NSNull() as Any }
            var codespace: Object = [:]
            if project.branch != old.branch { codespace["baseRef"] = project.branch }
            if project.devcontainer != old.devcontainer { codespace["devcontainerPath"] = project.devcontainer }
            if project.idleMinutes != old.idleMinutes { codespace["idleTimeoutMinutes"] = project.idleMinutes }
            if project.machine != old.machine { codespace["machine"] = project.machine.isEmpty ? NSNull() : project.machine as Any }
            if !codespace.isEmpty { params["codespace"] = codespace }
            return params
        }
    }

    /// The reply of `cloudSettings.removePlan`. `names` turns project ids into names.
    static func removalPlan(_ json: Object, names: [String: String]) -> RemovalPlan? {
        guard let id = string(json["planId"]), let account = string(json["accountId"]) else { return nil }
        let unchecked = json["unchecked"] as? [String] ?? []
        let warning = string(json["checkError"]) ?? (unchecked.isEmpty ? nil : "Not checked: \(unchecked.joined(separator: ", "))")
        return RemovalPlan(
            id: id, accountId: account, name: string(json["dockerId"]) ?? "this account",
            projects: (json["projects"] as? [String] ?? []).map { names[$0] ?? $0 },
            live: objects(json["live"]).compactMap { string($0["name"]) }, warning: warning, lines: json["lines"] as? [String] ?? []
        )
    }
}
