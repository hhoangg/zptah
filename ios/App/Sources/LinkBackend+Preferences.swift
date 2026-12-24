import Foundation
import UIKit
import UserNotifications
import ZptahShared
import ZptahUI

/// The account at the server and this phone's own settings (part 4.8). Anything that needs a passkey check is not
/// offered: this build cannot make one.
extension LinkBackend: PreferencesBackend {
    var canUsePasskeyForAccount: Bool { false }
    var canDeleteAccount: Bool { false }
    var phoneFingerprint: String? { model.deviceFingerprint }

    func profile() async throws -> AccountProfile {
        let me = try await account("GET", "/api/me")
        guard let user = me["user"] as? [String: Any], let handle = user["handle"] as? String else { throw BackendError("The server sent no profile") }
        model.invitesLeft = me["invitesLeft"] as? Int
        return AccountProfile(displayName: user["displayName"] as? String ?? handle, handle: handle, invitesLeft: me["invitesLeft"] as? Int ?? 0)
    }

    func setDisplayName(_ name: String) async throws { _ = try await account("PATCH", "/api/me", ["displayName": name]) }

    func passkeys() async throws -> [PasskeyInfo] {
        let json = try await account("GET", "/api/passkeys")
        return (json["passkeys"] as? [[String: Any]] ?? []).compactMap { key in
            guard let id = key["id"] as? String, let name = key["name"] as? String, let created = Self.date(key["createdAt"]) else { return nil }
            return PasskeyInfo(id: id, name: name, createdAt: created, lastUsedAt: Self.date(key["lastUsedAt"]), backedUp: key["backedUp"] as? Bool ?? false)
        }
    }

    func addPasskey() async throws { throw BackendError("Add a passkey in the web app.") }
    func renamePasskey(_ id: String, to name: String) async throws { _ = try await account("PATCH", "/api/passkeys/\(Self.segment(id))", ["name": name]) }
    func removePasskey(_ id: String) async throws { throw BackendError("Remove a passkey in the web app.") }
    func replaceRecoveryCodes() async throws { throw BackendError("Make new codes in the web app.") }

    func signedInClients() async throws -> [SignedInClient] {
        let json = try await account("GET", "/api/sessions")
        return (json["sessions"] as? [[String: Any]] ?? []).compactMap { session in
            guard let id = session["id"] as? String, let seen = Self.date(session["lastSeenAt"]) else { return nil }
            let current = session["current"] as? Bool ?? false
            let agent = Self.client(session["userAgent"] as? String)
            return SignedInClient(id: id, name: current ? "This phone" : agent.name, isPhone: current || agent.phone, lastSeenAt: seen, current: current)
        }
        .sorted { ($0.current ? 1 : 0, $0.lastSeenAt) > ($1.current ? 1 : 0, $1.lastSeenAt) }
    }

    func signOut(client id: String) async throws { _ = try await account("DELETE", "/api/sessions/\(Self.segment(id))") }

    func invites() async throws -> InviteList {
        let json = try await account("GET", "/api/invites")
        let invites = (json["invites"] as? [[String: Any]] ?? []).compactMap { invite -> Invite? in
            guard let id = invite["id"] as? String, let created = Self.date(invite["createdAt"]), let expires = Self.date(invite["expiresAt"]) else { return nil }
            return Invite(id: id, createdAt: created, expiresAt: expires, usedAt: Self.date(invite["usedAt"]), revokedAt: Self.date(invite["revokedAt"]), usedBy: invite["usedBy"] as? String)
        }
        return InviteList(invites: invites, granted: json["granted"] as? Int ?? 0, remaining: json["remaining"] as? Int ?? 0)
    }

    func createInvite() async throws -> NewInvite {
        let json: [String: Any]
        do { json = try await account("POST", "/api/invites") } catch let error as APIError where error.code == "invites_paused" {
            throw InvitesPaused()
        }
        guard let code = json["code"] as? String, !code.isEmpty, let host = URL(string: model.prefs.baseURL) else { throw BackendError("The server sent no invite") }
        return NewInvite(address: "\(host.host ?? "")\(host.port.map { ":\($0)" } ?? "")/register", code: code)
    }

    func revokeInvite(_ id: String) async throws { _ = try await account("DELETE", "/api/invites/\(Self.segment(id))") }
    func deleteAccount() async throws { throw BackendError("The server cannot delete accounts yet.") }

    func signOut() async { await model.signOut() }
    func forgetPhone() async { await model.forgetPhone() }

    // MARK: Alerts

    func alertSettings() async -> AlertSettings {
        let permission: AlertSettings.Permission = switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
        case .notDetermined: .notAsked
        case .denied: .denied
        default: .allowed
        }
        let prefs = model.prefs
        return AlertSettings(permission: permission, on: prefs.alertsOn, paused: prefs.alertsPaused,
                             groups: [.init(id: "phone", title: "On this phone", asks: prefs.notifyAsks, finished: prefs.notifyFinished)], hasWidgets: true)
    }

    func setAlerts(_ settings: AlertSettings) async -> AlertSettings {
        let prefs = model.prefs
        model.objectWillChange.send()
        prefs.alertsOn = settings.on
        prefs.alertsPaused = settings.paused
        if let group = settings.groups.first {
            prefs.notifyAsks = group.asks
            prefs.notifyFinished = group.finished
        }
        if settings.on, settings.permission == .notAsked { _ = await model.notifications.requestPermission() }
        return await alertSettings()
    }

    func openSystemSettings() {
        if let url = URL(string: UIApplication.openNotificationSettingsURLString) { UIApplication.shared.open(url) }
    }

    func sendTestAlert() async -> TestAlertResult {
        let settings = await alertSettings()
        guard settings.on, settings.permission == .allowed else { return .off }
        let content = UNMutableNotificationContent()
        content.title = "zptah"
        content.body = "A test notification."
        content.sound = .default
        do { try await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "test", content: content, trigger: nil)) } catch { return .noAnswer }
        return .sent
    }

    var staysConnected: Bool { model.prefs.keepAlive }
    func setStaysConnected(_ on: Bool) { model.setKeepAlive(on) }

    // MARK: -

    /// One call to the server for the signed-in account. A session the server ended signs the phone out.
    func account(_ method: String, _ path: String, _ body: [String: Any]? = nil) async throws -> [String: Any] {
        let server = model.api
        let owner = model.prefs.owner
        do {
            let answer = try await server.call(method, path, body: body)
            // Signed out, or signed in as someone else, while it ran: the answer is not theirs.
            guard owner == model.prefs.owner, model.api.cookie != nil, server.baseURL == model.prefs.baseURL else { throw CancellationError() }
            return answer
        } catch let error as APIError where error.needsLogin {
            if model.api.cookie == nil { model.sessionLost() }
            throw error
        } catch let error as APIError where error.code == "fresh_required" {
            throw BackendError("Sign out and sign in again, then try at once.")
        }
    }

    static func date(_ value: Any?) -> Date? { (value as? Double).map { Date(timeIntervalSince1970: $0 / 1000) } }

    static func segment(_ id: String) -> String { id.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))) ?? "" }

    /// What a signed-in client is called, from its user agent.
    static func client(_ agent: String?) -> (name: String, phone: Bool) {
        guard let agent else { return ("Browser", false) }
        if agent.contains("zptah-ios") || agent.contains("CFNetwork") { return ("iPhone app", true) }
        if agent.contains("iPhone") || agent.contains("Android") { return ("Phone browser", true) }
        for (mark, name) in [("iPad", "iPad browser"), ("Macintosh", "Mac browser"), ("Windows", "Windows browser"), ("Linux", "Linux browser")] where agent.contains(mark) {
            return (name, false)
        }
        return ("Browser", false)
    }
}

extension LinkBackend: WidgetSettingsBackend {
    func widgetSettings() -> WidgetSettings? {
        guard let folder = model.mirror.folder else { return nil }
        let store = WidgetStore(folder: folder)
        let state = store.state() ?? WidgetState()
        let shown = state.computers.max { $0.savedAt < $1.savedAt }
        var options = store.options()
        options.hideWhileLocked = model.shared.hideWhileLocked
        return WidgetSettings(options: options, computers: state.paired, monos: shown?.monos ?? [], refreshedAt: shown?.savedAt,
                              liveActivity: .init(shown: model.shared.showActivities, which: "Started here"))
    }

    func setWidgetOptions(_ options: WidgetOptions) {
        guard model.signedIn, let folder = model.mirror.folder else { return }
        let store = WidgetStore(folder: folder)
        try? store.save(options)
        model.shared.hideWhileLocked = options.hideWhileLocked
        // What was just turned off leaves the kept state at once, also with no computer reachable.
        if let state = store.state() {
            try? store.save(WidgetStore.merged(state, paired: state.paired, reading: nil, offline: nil, options: options))
        }
        model.publishWidgets()
        model.mirror.redraw()
    }

    func setLiveActivities(_ on: Bool) {
        model.shared.showActivities = on
        if !on { model.activities.endAll() }
        model.objectWillChange.send()
    }

    func refreshWidgets() async {
        await model.refreshWorkspace()
        model.publishWidgets()
        model.mirror.redraw()
    }
}
