import Foundation
import ZptahUI
import ZptahWire

/// The cloud over the real link. Each call that can bill is one request for one tap: nothing here retries or repeats
/// it, and a lost answer keeps its command id (`AppModel.request`), so the same decision cannot run twice.
extension LinkBackend: CloudBackend {
    /// The computer lists "cloud" among what it can do; without it no page of the cloud is offered.
    var offersCloud: Bool { has("cloud") }
    /// Both of the computer's toggles for moves are on, and this phone has Control.
    var canMoveSessions: Bool { store.computer.canControl && has("cloud") && has("cloudMove") }
    /// No method takes back a move the computer waits to confirm.
    var canWithdrawMove: Bool { false }

    private func has(_ capability: String) -> Bool {
        (model.desktopState["capabilities"] as? [String])?.contains(capability) == true
    }

    func cloudInstances() async throws -> CloudList {
        Wire.cloudList(try await ask("cloud.instances", [:]))
    }

    func stop(instance: CloudInstance) async throws -> String? {
        try await stopCloud(["kind": instance.kind, "instance": instance.instance])
    }

    func stop(session: String) async throws -> String? {
        try await stopCloud(["sessionId": session])
    }

    private func stopCloud(_ params: [String: Any]) async throws -> String? {
        let reply = try await ask("cloud.stop", params)
        let warning = reply["warning"] as? String
        guard reply["stopped"] as? Bool == true else { throw BackendError(warning ?? "The computer did not stop it") }
        return warning
    }

    func resume(session: String) async throws {
        let reply = try await ask("cloud.resume", ["sessionId": session])
        guard reply["accepted"] as? Bool != false else { throw BackendError("\(store.computer.name) did not start it") }
    }
    func retryStart(session: String) async throws { try await cloud("cloud.retryStart", session) }
    func keepRunning(session: String) async throws { try await cloud("cloud.keepRunning", session) }
    func cancelMove(session: String) async throws {
        try await cloud("cloud.cancelMove", session)
        forgetMove(session: session)
    }

    /// Always a new instance, which is what the sheet says.
    func moveToCloud(session: String, kind: String?) async throws {
        guard let kind else { throw BackendError("Choose where it runs") }
        _ = try await ask("cloud.moveToCloud", ["sessionId": session, "target": ["kind": kind, "instance": "new"]])
        // The computer says nothing about a session that is still on it, until it is off.
        leaving.insert(session)
        showAll(session: session)
    }

    func forgetMove(session: String) {
        returning.remove(session)
        leaving.remove(session)
        showAll(session: session)
    }

    /// The computer only opens its own confirmation: the chat says so until the session is off the cloud.
    func moveToLocal(session: String) async throws {
        try await cloud("cloud.moveToLocal", session)
        returning.insert(session)
        showAll(session: session)
    }

    private func cloud(_ method: String, _ session: String) async throws {
        _ = try await ask(method, ["sessionId": session])
    }

    func cloudSettings() async throws -> CloudSettingsInfo {
        try settings(try await ask("cloudSettings.get", [:]))
    }

    func change(_ change: CloudSettingsChange) async throws -> CloudSettingsInfo {
        try settings(try await ask("cloudSettings.update", Wire.cloudChange(change)))
    }

    func removalPlan(account: CloudSettingsInfo.Account) async throws -> RemovalPlan {
        try plan(try await ask("cloudSettings.removePlan", ["accountId": account.id]))
    }

    func remove(_ plan: RemovalPlan, deleteSandboxes: Bool) async throws -> RemovalPlan? {
        let reply = try await ask("cloudSettings.removeAccount", ["accountId": plan.accountId, "planId": plan.id, "deleteSandboxes": deleteSandboxes])
        switch reply["outcome"] as? String {
        case "done": return nil
        case "changed": return try self.plan(reply["plan"] as? [String: Any] ?? [:])
        default: throw BackendError("The computer sent an answer this app cannot read")
        }
    }

    private func settings(_ reply: [String: Any]) throws -> CloudSettingsInfo {
        guard let info = Wire.cloudSettings(reply) else { throw BackendError("The computer sent an answer this app cannot read") }
        return info
    }

    private func plan(_ reply: [String: Any]) throws -> RemovalPlan {
        let names = Dictionary(store.projectList.map { ($0.id, $0.name) }, uniquingKeysWith: { first, _ in first })
        guard let plan = Wire.removalPlan(reply, names: names) else { throw BackendError("The computer sent an answer this app cannot read") }
        return plan
    }
}
