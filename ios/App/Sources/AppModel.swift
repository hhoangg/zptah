import Foundation
import SwiftUI
import UIKit
import ZptahUI

/// JSON helpers: the Rust core passes JSON text across the boundary.
enum JSON {
    static func object(_ text: String) -> [String: Any] { (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] ?? [:] }
    static func array(_ text: String) -> [[String: Any]] { (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [[String: Any]] ?? [] }
    static func text(_ value: Any) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: value) else { return "{}" }
        return String(decoding: data, as: UTF8.self)
    }
}

struct SessionCard: Identifiable, Hashable {
    let id: String
    let title: String
    let monoId: String?
    let busy: Bool
    let waiting: String?
    let updatedAt: Double

    init?(_ json: [String: Any]) {
        guard let id = json["id"] as? String else { return nil }
        self.id = id
        title = json["title"] as? String ?? "Session"
        monoId = json["monoId"] as? String
        busy = json["busy"] as? Bool ?? false
        waiting = json["waiting"] as? String
        updatedAt = json["updatedAt"] as? Double ?? 0
    }
}

struct MonoCard: Identifiable, Hashable {
    let id: String
    let name: String
    let lastMessage: String?
    let status: String?

    init?(_ json: [String: Any]) {
        guard let id = json["id"] as? String, let name = json["name"] as? String else { return nil }
        self.id = id
        self.name = name
        lastMessage = json["lastMessage"] as? String
        status = json["status"] as? String
    }
}

/// A conversation to open: a session id, or `mono:<id>` for a Mono.
struct ChatTarget: Hashable, Identifiable {
    let kind: String // "session" or "mono"
    let id: String
    let title: String
    // The Chief's conversation has its own id (`CHIEF_CONVERSATION_ID` in web/protocol).
    var conversationId: String { kind == "mono" && id != "chief" ? "mono:\(id)" : id }
}

/// Forwards Rust callbacks (any thread) to the main actor.
final class LinkEvents: LinkListener, @unchecked Sendable {
    weak var model: AppModel?
    init(model: AppModel) { self.model = model }
    func onStatus(status: LinkStatus) {
        Task { @MainActor in
            self.model?.linkStatus = status
            if case .needsLogin = status { self.model?.sessionLost() }
        }
    }
    func onState(stateJson: String) { Task { @MainActor in self.model?.desktopState = JSON.object(stateJson) } }
    func onWatchFrame(rid: UInt32, frameJson: String) { Task { @MainActor in self.model?.watchFrame(rid: rid, json: frameJson) } }
    func onWatchClosed(rid: UInt32, error: String?) { Task { @MainActor in self.model?.watchClosed(rid: rid, error: error) } }
    func onPresence(online: Bool) { Task { @MainActor in self.model?.desktopOnline = online } }
}

/// How checking a computer's changed key went.
enum VerifyOutcome: Equatable {
    case confirm(String)
    case verified, mismatch, incomplete, notFound, unreachable
}

@MainActor
final class AppModel: ObservableObject {
    let prefs = Preferences()
    let notifications = NotificationCenterBridge()
    let keepAlive = KeepAlive()

    @Published var signedIn = SessionCookie.value(for: Preferences.storedBaseURL) != nil
    @Published var busy = false
    /// Why the last sign-in did not work (S118).
    @Published var signInProblem: SignInProblem?
    /// The server ended the session (S122), as opposed to signing out here.
    @Published var signedOut = false
    /// The server asks for a new set of recovery codes before anything else (S121).
    @Published var needsCodes = false
    @Published var error: String?
    @Published var desktops: [Desktop] = []
    @Published var currentDesktop: Desktop?
    @Published var linkStatus: LinkStatus = .connecting
    @Published var desktopState: [String: Any] = [:]
    @Published var desktopOnline = true
    @Published var monos: [MonoCard] = []
    @Published var sessions: [SessionCard] = []
    /// A chat to open from a deep link or a notification tap.
    @Published var pendingRoute: ChatTarget?
    @Published var deviceFingerprint: String?

    private(set) var link: LinkClient?
    private var events: LinkEvents?
    private var watches = WatchRouter()
    @Published private(set) var lastWorkspaceJson: String?
    /// When that was read.
    private(set) var workspaceAt: Date?
    /// The computer is connected and did not answer, and nothing was read from it before.
    @Published private(set) var workspaceFailed = false
    /// The pinned and the new fingerprint, while the link is stopped on a changed key.
    @Published private(set) var changedKey: (pinned: String, now: String)?
    private var pollTask: Task<Void, Never>?
    private(set) var visibleChat: ChatTarget?

    var api: WorkerAPI { WorkerAPI(baseURL: prefs.baseURL) }
    var confirmed: Bool { if case .confirmed = linkStatus { return true } else { return false } }
    var canControl: Bool { if case .confirmed(let p) = linkStatus { return p == "control" } else { return false } }

    init() {
        notifications.model = self
        keepAlive.onChange = { [weak self] _ in self?.link?.wake() }
        if prefs.keepAlive { keepAlive.start() }
        if let key = Keychain.data(KeychainKey.devicePrivateKey), let pub = try? devicePublicKey(privateKey: key) {
            deviceFingerprint = keyFingerprint(publicKey: pub)
        }
    }

    // MARK: Sign-in and device

    func signIn() async {
        busy = true; error = nil; signInProblem = nil
        defer { busy = false }
        do {
            try await PasskeySignIn().signIn(api: api)
            signedIn = true
            signedOut = false
            try await ensureDevice()
            await loadDesktops()
        } catch {
            // Past the passkey the user is signed in, and the failure is about this device.
            if signedIn { self.error = error.localizedDescription } else { signInProblem = Self.problem(error) }
        }
    }

    /// What S118 says for a failed sign-in.
    static func problem(_ error: Error) -> SignInProblem {
        if let failure = error as? PasskeySignIn.Failure { return failure.cancelled ? .cancelled : .other(failure.errorDescription ?? "The passkey was not used.") }
        if error is URLError { return .unreachable }
        guard let api = error as? APIError else { return .other(error.localizedDescription) }
        return switch api.code {
        case "blocked": .blocked
        case "unauthorized", "not_found": .unknownPasskey
        case "rate_limited": .tooMany(minutes: api.retryAfter.map { max(1, ($0 + 59) / 60) })
        default: .other(api.message)
        }
    }

    /// Asks whether new recovery codes are due. A failed question keeps the user in the app.
    func checkRecoveryCodes() async {
        guard let me = try? await api.me() else { return }
        if let handle = (me["user"] as? [String: Any])?["handle"] as? String { prefs.lastHandle = handle }
        let due = me["recoveryAckAt"] is NSNull || (me["recoveryCodesLeft"] as? Int).map { $0 <= 2 } == true
        if me["recoveryOnly"] as? Bool != true, needsCodes != due { needsCodes = due }
    }

    /// The server no longer takes this session.
    func sessionLost() {
        guard signedIn else { return }
        disconnect()
        currentDesktop = nil
        desktops = []
        needsCodes = false
        signedOut = true
        signedIn = false
    }

    func signOut() async {
        await signOut(from: api)
    }

    /// Signs out of `server` (the one that issued the cookie), not whatever `prefs.baseURL` says by then.
    private func signOut(from server: WorkerAPI) async {
        disconnect()
        await server.logout(deviceId: prefs.deviceId)
        needsCodes = false
        signedOut = false
        signedIn = false
        desktops = []
    }

    /// Signs out of the current server first, then switches. The old cookie is only ever sent to the old server.
    func switchServer(to url: String) async {
        guard url != prefs.baseURL else { return }
        let old = api
        await signOut(from: old)
        prefs.baseURL = url
        prefs.deviceId = nil
    }

    /// Creates the device key once (Keychain, this device only) and registers its public half with the Worker.
    func ensureDevice() async throws {
        var privateKey = Keychain.data(KeychainKey.devicePrivateKey)
        if privateKey == nil {
            let key = generateDeviceKey()
            guard Keychain.set(key.privateKey, for: KeychainKey.devicePrivateKey) else { throw APIError(status: 0, code: "keychain", message: "Could not store the device key") }
            privateKey = key.privateKey
            prefs.deviceId = nil
        }
        let publicKey = try devicePublicKey(privateKey: privateKey!)
        deviceFingerprint = keyFingerprint(publicKey: publicKey)
        if prefs.deviceId == nil {
            prefs.deviceId = try await api.registerDevice(name: "zptah on \(UIDevice.current.model)", publicKey: publicKey)
        }
    }

    func loadDesktops() async {
        do {
            desktops = try await api.desktops()
            error = nil
            await checkRecoveryCodes()
        } catch let e as APIError where e.needsLogin {
            sessionLost()
        } catch {
            self.error = error.localizedDescription
        }
    }

    // MARK: Link

    func open(_ desktop: Desktop) async {
        disconnect()
        currentDesktop = desktop
        prefs.lastDesktopId = desktop.id
        linkStatus = .connecting
        do {
            try await ensureDevice()
            guard let deviceId = prefs.deviceId, let privateKey = Keychain.data(KeychainKey.devicePrivateKey),
                  let cookie = api.cookie else { sessionLost(); return }
            async let grant = api.requestGrant(desktopId: desktop.id, deviceId: deviceId)
            async let directory = api.directory(desktop.id)
            if try await grant == "revoked" {
                linkStatus = .stopped(reason: "revoked", message: "This device was revoked on the desktop. Remove it there to ask again.")
                return
            }
            let entry = try await directory
            let pinned = Keychain.data(KeychainKey.desktopPin(desktop.id))
            switch checkDesktopPin(directoryPublicKey: entry.publicKey, directoryFingerprint: entry.fingerprint, pinnedPublicKey: pinned) {
            case .new: Keychain.set(entry.publicKey, for: KeychainKey.desktopPin(desktop.id))
            case .match: break
            case .changed:
                changedKey = (pinned.map { keyFingerprint(publicKey: $0) } ?? "", keyFingerprint(publicKey: entry.publicKey))
                linkStatus = .stopped(reason: "key_changed", message: "This desktop's key changed since you first connected. Check the fingerprint on the desktop before trusting it again (Settings › Forget desktop keys).")
                return
            case .invalid:
                linkStatus = .stopped(reason: "bad_directory", message: "The server sent a desktop key that does not match its fingerprint.")
                return
            }
            let events = LinkEvents(model: self)
            self.events = events
            link = try LinkClient.connect(config: LinkConfig(
                baseUrl: prefs.baseURL,
                desktopId: desktop.id,
                deviceId: deviceId,
                desktopPublicKey: entry.publicKey,
                devicePrivateKey: privateKey,
                deviceName: "zptah on \(UIDevice.current.model)",
                userAgent: "zptah-ios/\(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0") (iOS \(UIDevice.current.systemVersion))",
                sessionCookie: cookie
            ), listener: events)
            startPolling()
        } catch let e as APIError where e.needsLogin {
            sessionLost()
        } catch let e as APIError where e.code == "not_found" {
            linkStatus = .stopped(reason: "404", message: e.message)
        } catch let e as APIError where e.code == "blocked" {
            linkStatus = .stopped(reason: "4011", message: e.message)
        } catch {
            linkStatus = .stopped(reason: "connect", message: error.localizedDescription)
        }
    }

    func disconnect() {
        pollTask?.cancel(); pollTask = nil
        link?.close(); link = nil
        watches.reset()
        lastWorkspaceJson = nil
        workspaceAt = nil
        workspaceFailed = false
        monos = []; sessions = []
    }

    /// The open computer got a new name or look; the link stays.
    func renamed(_ desktop: Desktop) {
        if currentDesktop?.id == desktop.id { currentDesktop = desktop }
    }

    /// Leaves the computer shown. With `next`, opens that one at once.
    func switchTo(_ next: Desktop?) {
        disconnect()
        currentDesktop = next
        linkStatus = .connecting
        // Not tied to the screen that asked: that one goes away.
        if let next { Task { await open(next) } }
    }

    // MARK: A changed key

    /// The full fingerprint of the computer's key as the server has it now, checked against its own record.
    private func directoryKey(_ desktopId: String) async throws -> (key: Data, fingerprint: String)? {
        let entry = try await api.directory(desktopId)
        guard checkDesktopPin(directoryPublicKey: entry.publicKey, directoryFingerprint: entry.fingerprint, pinnedPublicKey: nil) != .invalid else { return nil }
        return (entry.publicKey, keyFingerprint(publicKey: entry.publicKey))
    }

    /// Compares the computer's own check-code link with the key the server has. Writes nothing.
    func verifyKey(link: String) async -> VerifyOutcome {
        guard let desktop = currentDesktop else { return .notFound }
        guard let expected = VerifyLink.fingerprint(link, server: prefs.baseURL, desktopId: desktop.id) else { return .incomplete }
        do {
            guard let entry = try await directoryKey(desktop.id) else { return .unreachable }
            return entry.fingerprint == expected ? .confirm(expected) : .mismatch
        } catch let e as APIError where e.code == "not_found" || e.code == "forbidden" {
            return .notFound
        } catch {
            return .unreachable
        }
    }

    /// The only way a pin is replaced: after the person compared `fingerprint`, and only if the key read again
    /// right now still has it.
    func trustKey(fingerprint: String) async -> VerifyOutcome {
        guard let desktop = currentDesktop else { return .notFound }
        do {
            guard let entry = try await directoryKey(desktop.id) else { return .unreachable }
            guard entry.fingerprint == fingerprint else { return .mismatch }
            guard Keychain.set(entry.key, for: KeychainKey.desktopPin(desktop.id)) else { return .unreachable }
            return .verified
        } catch let e as APIError where e.code == "not_found" || e.code == "forbidden" {
            return .notFound
        } catch {
            return .unreachable
        }
    }

    func request(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        guard let link else { throw LinkError.NotReady }
        return JSON.object(try await link.request(method: method, paramsJson: JSON.text(params)))
    }

    /// `opened` gets the rid before any frame is delivered; returning false stops the watch at once.
    func watch(conversationId: String, tail: Int, opened: (UInt32) -> Bool, handler: @escaping (String?, String?) -> Void) async throws {
        guard let link else { throw LinkError.NotReady }
        let rid = try await link.watch(method: "conversation.watch", paramsJson: JSON.text(["conversationId": conversationId, "tail": tail]))
        // The snapshot may already have arrived (see `WatchRouter`); registering replays it in order.
        guard opened(rid) else { return stopWatch(rid) }
        watches.register(rid, handler)
    }

    func stopWatch(_ rid: UInt32) {
        watches.stop(rid)
        link?.stopWatch(rid: rid)
    }

    fileprivate func watchFrame(rid: UInt32, json: String) { watches.frame(rid, json) }

    fileprivate func watchClosed(rid: UInt32, error: String?) { watches.closed(rid, error) }

    /// Tells the desktop what is on screen so it does not also push it (and remembers it to skip local alerts).
    func setVisible(_ target: ChatTarget?) {
        visibleChat = target
        link?.sendPresence(kind: target?.kind, id: target?.id)
    }

    // MARK: Workspace polling and local alerts

    func refreshWorkspace() async {
        guard confirmed, let link else { return }
        do {
            let text = try await link.request(method: "workspace.list", paramsJson: "{}")
            let json = JSON.object(text)
            monos = (json["monos"] as? [[String: Any]] ?? []).compactMap(MonoCard.init)
            sessions = (json["sessions"] as? [[String: Any]] ?? []).compactMap(SessionCard.init).sorted { $0.updatedAt > $1.updatedAt }
            if let previous = lastWorkspaceJson {
                for alert in workspaceAlerts(previousJson: previous, nextJson: text) where alert.id != visibleChat?.id || UIApplication.shared.applicationState != .active {
                    if alert.kind == .finished ? !prefs.notifyFinished : !prefs.notifyAsks { continue }
                    await notifications.post(alert, model: self)
                }
            }
            workspaceAt = Date()
            if workspaceFailed { workspaceFailed = false }
            lastWorkspaceJson = text
        } catch {
            // The next poll retries; the status line shows a dropped link.
            if lastWorkspaceJson == nil, confirmed, desktopOnline { workspaceFailed = true }
        }
    }

    private func startPolling() {
        pollTask?.cancel()
        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                await self?.refreshWorkspace()
                try? await Task.sleep(nanoseconds: 15_000_000_000)
            }
        }
    }

    func foreground() {
        link?.wake()
        Task { await refreshWorkspace() }
    }

    func setKeepAlive(_ on: Bool) {
        objectWillChange.send()
        prefs.keepAlive = on
        if on { keepAlive.start() } else { keepAlive.stop() }
    }

    func forgetPins() {
        for desktop in desktops { Keychain.set(nil as Data?, for: KeychainKey.desktopPin(desktop.id)) }
    }

    // MARK: Deep links

    func handle(url: URL) {
        switch parseDeepLink(url: url.absoluteString) {
        case .session(let id): pendingRoute = ChatTarget(kind: "session", id: id, title: sessions.first { $0.id == id }?.title ?? "Session")
        case .mono(let id): pendingRoute = ChatTarget(kind: "mono", id: id, title: monos.first { $0.id == id }?.name ?? "Mono")
        case nil: break
        }
    }

    // MARK: Answers (also used by notification actions)

    func answerApproval(conversationId: String, requestId: String, allow: Bool) async throws {
        _ = try await request("session.answerApproval", ["conversationId": conversationId, "requestId": requestId, "decision": allow ? "allow" : "deny"])
    }

    func answerQuestion(conversationId: String, requestId: Int, reply: [String: Any]) async throws {
        _ = try await request("session.answerQuestion", ["conversationId": conversationId, "requestId": requestId, "reply": reply])
    }
}

extension LinkStatus {
    var label: String {
        switch self {
        case .connecting: return "Connecting…"
        case .pending: return "Confirm this device on your desktop"
        case .confirmed(let permission): return permission == "control" ? "Connected" : "Connected (read only)"
        case .offline: return "Desktop offline"
        case .reconnecting(let s): return s == 0 ? "Reconnecting…" : "Reconnecting in \(s)s"
        case .needsLogin: return "Sign in again"
        case .stopped(_, let message): return message
        }
    }
}
