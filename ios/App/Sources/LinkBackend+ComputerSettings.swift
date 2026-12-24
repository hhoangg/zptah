import Foundation
import ZptahUI
import ZptahWire

/// Part 4.7 on the real link. Only what the desktop lets a remote device do is here; anything that needs a passkey
/// check is not offered, because this build cannot make one.
extension LinkBackend: ComputerSettingsBackend {
    var computerKey: String { model.currentDesktop?.id ?? "" }
    var canUsePasskeyForDevices: Bool { false }

    /// The computer on screen, so that an answer or a second step never lands on another one.
    private func current() throws -> Desktop {
        guard let desktop = model.currentDesktop else { throw BackendError("No computer is open") }
        return desktop
    }

    private func still(_ desktop: Desktop) throws {
        guard model.currentDesktop?.id == desktop.id else { throw CancellationError() }
    }

    private func reached() throws {
        guard model.confirmed, model.desktopOnline else { throw BackendError("\(store.computer.name) cannot be reached now") }
    }

    /// Each value is read on its own; one that fails is left out.
    func computerSummary() async -> ComputerSummary {
        guard let desktop = model.currentDesktop else { return ComputerSummary() }
        var summary = ComputerSummary(computerId: desktop.id, os: desktop.os.map(Self.system), fingerprint: model.computerFingerprint(desktop.id).map(Self.short))
        if let grants = try? await account("GET", "/api/desktops/\(Self.segment(desktop.id))/grants") {
            summary.devicesToConfirm = (grants["grants"] as? [[String: Any]] ?? []).filter { $0["state"] as? String == "pending" }.count
        }
        if let peers = try? await model.api.peers(desktop.id) { summary.linkedComputers = peers.count }
        guard model.confirmed, model.desktopOnline, model.currentDesktop?.id == desktop.id else { return summary }
        if let status = try? await updateStatus(), status.available { summary.updateVersion = status.latest }
        if let shared = try? await selection(), !shared.projects.isEmpty {
            summary.projectsShared = "\(shared.projects.filter(\.shared).count) of \(shared.projects.count)"
        }
        if let health = try? await health(), let used = health.usedBytes, let total = health.totalBytes, total > 0, health.reasons.contains("memory") {
            summary.healthNote = "Memory \(Int((used / total * 100).rounded()))%"
        }
        return model.currentDesktop?.id == desktop.id ? summary : ComputerSummary()
    }

    func devices() async throws -> DeviceList {
        let desktop = try current()
        let grants = try await account("GET", "/api/desktops/\(Self.segment(desktop.id))/grants")
        let known = (try? await account("GET", "/api/devices"))?["devices"] as? [[String: Any]] ?? []
        try still(desktop)
        let seen = Dictionary(known.compactMap { device in (device["id"] as? String).flatMap { id in Self.date(device["lastSeenAt"]).map { (id, $0) } } }, uniquingKeysWith: { first, _ in first })
        let devices = (grants["grants"] as? [[String: Any]] ?? []).compactMap { grant -> DeviceAccess? in
            guard let id = grant["deviceId"] as? String, let name = grant["deviceName"] as? String, let state = grant["state"] as? String, state != "revoked" else { return nil }
            let own = id == model.prefs.deviceId
            let access: DeviceAccess.Access = state == "pending" ? .waiting : grant["permission"] as? String == "control" ? .control : .read
            return DeviceAccess(id: id, name: own ? "This phone" : name, fingerprint: Self.short(grant["fingerprint"] as? String ?? ""),
                                access: access, form: own ? .phone : .other, current: own, lastUsed: seen[id],
                                requestedRead: access == .control && grant["requestedPermission"] as? String == "read")
        }
        let terminal = (model.desktopState["capabilities"] as? [String])?.contains("terminal") == true
        return DeviceList(devices: devices.sorted { $0.current && !$1.current }, webTerminal: terminal ? true : nil)
    }

    func confirm(device: DeviceAccess) async throws { throw BackendError("Confirm it on the computer.") }
    func revoke(device: DeviceAccess) async throws { throw BackendError("Revoke it on the computer or in the web app.") }

    /// Saying no needs no passkey: the server gives a single-use ticket to a device the computer confirmed, and the
    /// computer checks it.
    func deny(device: DeviceAccess) async throws {
        try reached()
        let desktop = try current()
        guard let own = model.prefs.deviceId else { throw BackendError("This phone is not paired") }
        let answer = try await account("POST", "/api/desktops/\(Self.segment(desktop.id))/grants/\(Self.segment(own))/approve-ticket",
                                       ["targetDeviceId": device.id, "decision": "deny"])
        try still(desktop)
        guard let ticket = answer["ticket"] as? String else { throw BackendError("The server sent no ticket") }
        _ = try await ask("device.deny", ["deviceId": device.id, "ticket": ticket])
    }

    func lowerToReadOnly() async throws {
        let desktop = try current()
        guard let own = model.prefs.deviceId else { throw BackendError("This phone is not paired") }
        _ = try await account("PUT", "/api/desktops/\(Self.segment(desktop.id))/grants/\(Self.segment(own))", ["requestedPermission": "read"])
    }

    func usageAccounts(refresh: Bool) async throws -> [UsageAccount] {
        try reached()
        // The names of the accounts come with the models of a project; without one they stay "Account".
        var catalog: ModelCatalog?
        if let project = store.projectList.first { catalog = Wire.catalog((try? await ask("models.list", ["projectId": project.id])) ?? [:]) }
        var found: [UsageAccount] = []
        var failure: Error?
        for (provider, title) in [("claude", "Claude"), ("codex", "Codex")] {
            var params: [String: Any] = ["provider": provider]
            if refresh { params["refresh"] = true }
            do {
                let reply = try await ask("accounts.usage", params)
                let accounts = reply["accounts"] as? [String: Any] ?? [:]
                let known = catalog?.accounts.filter { $0.provider == provider } ?? []
                // The order of the computer's own list, then whatever it did not name.
                let ids = known.map(\.id).filter { accounts[$0] != nil } + accounts.keys.filter { id in !known.contains { $0.id == id } }.sorted()
                for id in ids {
                    guard let value = accounts[id] as? [String: Any] else { continue }
                    let meters = (value["meters"] as? [[String: Any]] ?? []).compactMap { meter -> UsageAccount.Meter? in
                        guard let title = meter["title"] as? String, let percent = (meter["usedPercent"] as? NSNumber)?.doubleValue else { return nil }
                        return .init(title: title, percent: Int(percent.rounded()), reset: meter["reset"] as? String ?? "")
                    }
                    let status = value["status"] as? [String: Any]
                    found.append(UsageAccount(
                        id: id, provider: title, name: known.first { $0.id == id }?.label ?? "Account",
                        inUse: catalog?.account == id, updatedAt: Self.date(value["updatedAt"]), stale: value["stale"] as? Bool == true,
                        problem: status?["detail"] as? String ?? status?["label"] as? String, meters: meters
                    ))
                }
            } catch {
                failure = error
            }
        }
        if found.isEmpty, let failure { throw failure }
        return found
    }

    func updateStatus() async throws -> UpdateStatus {
        try reached()
        let reply = try await ask("desktop.updateStatus", [:])
        guard let current = reply["current"] as? String, let latest = reply["latest"] as? String else { throw BackendError("\(store.computer.name) sent no version") }
        return UpdateStatus(current: current, latest: latest, available: reply["updateAvailable"] as? Bool == true,
                            running: running(reply["runningSessions"]), lastFailure: reply["lastFailure"] as? String, checkError: reply["error"] as? String)
    }

    private func running(_ value: Any?) -> [RunningSession] {
        (value as? [[String: Any]] ?? []).compactMap { item in
            guard let id = item["id"] as? String else { return nil }
            let session = store.sessions.first { $0.id == id }
            let age = session.map { "\(max(0, Int(store.clock().timeIntervalSince($0.at) / 60)))m" }
            return RunningSession(id: id, title: item["title"] as? String ?? "A session", note: session?.subtitle ?? "", age: age ?? "")
        }
    }

    /// `confirm` goes only when the user saw the sessions it interrupts.
    func update(confirmed: Bool) async throws -> UpdateAnswer {
        try reached()
        guard store.computer.canControl else { throw BackendError("Updating needs Control") }
        let reply = try await ask("desktop.update", confirmed ? ["confirm": true] : [:])
        switch reply["status"] as? String {
        case "updating": return .updating
        case "up_to_date": return .upToDate
        case "confirmation_required": return .needsConfirmation(running(reply["runningSessions"]))
        default: throw BackendError(reply["message"] as? String ?? "\(store.computer.name) did not start the update")
        }
    }

    func reconnect() {
        if let desktop = model.currentDesktop { model.switchTo(desktop) }
    }

    /// Only with the computer's answer: there is nothing to forget on the phone alone while the computer still knows it.
    func forgetComputer() async throws {
        let desktop = try current()
        guard model.confirmed, model.desktopOnline else {
            throw BackendError("\(desktop.name) cannot be reached, so it still knows this phone. Try again when it is online.")
        }
        _ = try await ask("device.leave", [:])
        ShareFile.clear()
        model.notifications.removeAll()
        model.activities.endAll()
        model.shared.setControl(false, desktop.id)
        // Or the next launch would open it again by itself, and its chats would keep their marks.
        model.forgetLocal(desktop.id)
        store.marks.forget(store.sessions.map(\.chat) + store.monos.map(\.chat))
        if model.currentDesktop?.id == desktop.id { model.switchTo(nil) }
    }

    func revokeComputer() async throws { throw BackendError("Revoke it in the web app, with your passkey.") }

    func diagnostics() async -> BugReport.Diagnostics {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let desktop = [model.currentDesktop?.appVersion, model.currentDesktop?.os.map(Self.system)].compactMap { $0 }.joined(separator: ", ")
        return .init(app: "zptah for phones \(version)", desktop: desktop.isEmpty ? "unknown" : desktop,
                     link: model.confirmed && model.desktopOnline ? "connected" : "not connected", errors: model.errorLog)
    }

    /// The computer does not send these to a phone yet.
    func integrations() async throws -> Integrations? { nil }

    private static func system(_ os: String) -> String {
        switch os {
        case "macos", "darwin": "macOS"
        case "linux": "Linux"
        case "windows", "win32": "Windows"
        default: os
        }
    }

    /// "3f9a 07c2 e51b"
    private static func short(_ fingerprint: String) -> String {
        let start = Array(fingerprint.prefix(12))
        return stride(from: 0, to: start.count, by: 4).map { String(start[$0..<min($0 + 4, start.count)]) }.joined(separator: " ")
    }
}
