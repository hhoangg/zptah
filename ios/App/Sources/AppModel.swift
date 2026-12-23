import Foundation
import SwiftUI
import UIKit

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
    var conversationId: String { kind == "mono" ? "mono:\(id)" : id }
}

/// Forwards Rust callbacks (any thread) to the main actor. They arrive after a hop, so each carries the ticket of its
/// link: what a closed link still says is dropped.
final class LinkEvents: LinkListener, @unchecked Sendable {
    private weak var model: AppModel?
    private let ticket: LinkConnection<LinkClient>.Ticket

    init(model: AppModel, ticket: LinkConnection<LinkClient>.Ticket) {
        self.model = model
        self.ticket = ticket
    }

    private func deliver(_ change: @escaping @MainActor (AppModel) -> Void) {
        Task { @MainActor in
            guard let model = self.model else { return }
            model.connection.deliver(self.ticket) { change(model) }
        }
    }

    func onStatus(status: LinkStatus) { deliver { $0.linkStatus = status } }
    func onState(stateJson: String) { deliver { $0.desktopState = JSON.object(stateJson) } }
    func onWatchFrame(rid: UInt32, frameJson: String) { deliver { $0.watchFrame(rid: rid, json: frameJson) } }
    func onWatchClosed(rid: UInt32, error: String?) { deliver { $0.watchClosed(rid: rid, error: error) } }
    func onPresence(online: Bool) { deliver { $0.desktopOnline = online } }
}

@MainActor
final class AppModel: ObservableObject {
    let prefs = Preferences()
    let notifications = NotificationCenterBridge()
    let keepAlive = KeepAlive()

    @Published var signedIn = SessionCookie.value(for: Preferences.storedBaseURL) != nil
    @Published var busy = false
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

    private(set) lazy var connection = makeConnection()
    var link: LinkClient? { connection.link }
    private let secrets = PhoneSecrets(store: Keychain())
    private var watches = WatchRouter()
    private var lastWorkspaceJson: String?
    private var pollTask: Task<Void, Never>?
    private(set) var visibleChat: ChatTarget?

    var api: WorkerAPI { WorkerAPI(baseURL: prefs.baseURL) }
    var confirmed: Bool { if case .confirmed = linkStatus { return true } else { return false } }
    var canControl: Bool { if case .confirmed(let p) = linkStatus { return p == "control" } else { return false } }

    init() {
        notifications.model = self
        keepAlive.onChange = { [weak self] _ in self?.link?.wake() }
        if prefs.keepAlive { keepAlive.start() }
        if let key = try? secrets.store.read(KeychainKey.devicePrivateKey), let pub = try? devicePublicKey(privateKey: key) {
            deviceFingerprint = keyFingerprint(publicKey: pub)
        }
    }

    // MARK: Sign-in and device

    func signIn() async {
        busy = true; error = nil
        defer { busy = false }
        do {
            try await PasskeySignIn().signIn(api: api)
            signedIn = true
            try await ensureDevice()
            await loadDesktops()
        } catch {
            self.error = error.localizedDescription
        }
    }

    func signOut() async {
        await signOut(from: api)
    }

    /// Signs out of `server` (the one that issued the cookie), not whatever `prefs.baseURL` says by then.
    private func signOut(from server: WorkerAPI) async {
        disconnect()
        currentDesktop = nil
        await server.logout(deviceId: prefs.deviceId)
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

    /// Makes this phone a new device: another key, no server id, no pinned computers, signed out. Every computer has to
    /// confirm it again. The pins only ever go this way.
    func forgetPhone() async {
        let old = api
        let id = prefs.deviceId
        disconnect()
        do { try secrets.forgetPhone() } catch { self.error = error.localizedDescription; return }
        prefs.deviceId = nil
        deviceFingerprint = nil
        // The server wants a recent sign-in for this; without one the old entry stays in the account's device list.
        var listed = false
        if let id { do { try await old.forgetDevice(id) } catch { listed = (error as? APIError)?.status != 404 } }
        await signOut(from: old)
        error = listed ? "This phone was forgotten here, but your account still lists it. Remove it in the web app under Devices." : nil
    }

    /// Creates the device key once (Keychain, this device only) and registers its public half with the Worker.
    func ensureDevice() async throws {
        let device = try secrets.deviceKey(create: { generateDeviceKey().privateKey })
        if device.isNew { prefs.deviceId = nil }
        let publicKey = try devicePublicKey(privateKey: device.key)
        deviceFingerprint = keyFingerprint(publicKey: publicKey)
        if prefs.deviceId == nil {
            let server = api
            let session = server.cookie
            let id = try await server.registerDevice(name: "zptah on \(UIDevice.current.model)", publicKey: publicKey)
            // Signed out or on another server by now: the id is of no use there.
            guard server.baseURL == prefs.baseURL, session == api.cookie else { throw CancellationError() }
            prefs.deviceId = id
        }
    }

    func loadDesktops() async {
        do {
            desktops = try await api.desktops()
            error = nil
        } catch let e as APIError where e.needsLogin {
            signedIn = false
        } catch {
            self.error = error.localizedDescription
        }
    }

    // MARK: Link

    private func makeConnection() -> LinkConnection<LinkClient> {
        LinkConnection(.init(
            device: { [weak self] in
                guard let self else { return nil }
                try await self.ensureDevice()
                guard let id = self.prefs.deviceId, let key = try self.secrets.store.read(KeychainKey.devicePrivateKey), let cookie = self.api.cookie else { return nil }
                return LinkDevice(id: id, privateKey: key, cookie: cookie)
            },
            grant: { [prefs] in try await WorkerAPI(baseURL: prefs.baseURL).requestGrant(desktopId: $0, deviceId: $1.id) },
            directory: { [prefs] in try await WorkerAPI(baseURL: prefs.baseURL).directory($0) },
            readPin: { [secrets] in try secrets.pin($0) },
            savePin: { [secrets] in try secrets.savePin($0, $1) },
            checkPin: { key, pinned in
                switch checkDesktopPin(directoryPublicKey: key.publicKey, directoryFingerprint: key.fingerprint, pinnedPublicKey: pinned) {
                case .new: .new
                case .match: .match
                case .changed: .changed
                case .invalid: .invalid
                }
            },
            connect: { [weak self] desktopId, device, key, ticket in
                guard let self else { throw CancellationError() }
                return try LinkClient.connect(config: LinkConfig(
                    baseUrl: self.prefs.baseURL,
                    desktopId: desktopId,
                    deviceId: device.id,
                    desktopPublicKey: key.publicKey,
                    devicePrivateKey: device.privateKey,
                    deviceName: "zptah on \(UIDevice.current.model)",
                    userAgent: "zptah-ios/\(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0") (iOS \(UIDevice.current.systemVersion))",
                    sessionCookie: device.cookie
                ), listener: LinkEvents(model: self, ticket: ticket))
            },
            close: { $0.close() }
        ))
    }

    func open(_ desktop: Desktop) async {
        disconnect()
        currentDesktop = desktop
        prefs.lastDesktopId = desktop.id
        linkStatus = .connecting
        await connection.open(desktop.id) { outcome in
            switch outcome {
            case .connected: startPolling()
            case .signedOut: signedIn = false
            case .revoked:
                linkStatus = .stopped(reason: "revoked", message: "This device was revoked on the desktop. Remove it there to ask again.")
            case .keyChanged:
                linkStatus = .stopped(reason: "key_changed", message: "This desktop's key changed since you first connected, so the app does not connect to it. If zptah was not set up again on that computer, somebody may be posing as it.")
            case .badDirectory:
                linkStatus = .stopped(reason: "bad_directory", message: "The server sent a desktop key that does not match its fingerprint.")
            case .failed(let e as APIError) where e.needsLogin: signedIn = false
            case .failed(let error): linkStatus = .stopped(reason: "connect", message: error.localizedDescription)
            }
        }
    }

    func disconnect() {
        pollTask?.cancel(); pollTask = nil
        connection.close()
        watches.reset()
        lastWorkspaceJson = nil
        monos = []; sessions = []
        // What the last computer said about itself is not true for the next one.
        desktopState = [:]
        desktopOnline = true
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
        guard confirmed else { return }
        // A failed read is retried by the next poll; the status line shows a dropped link.
        try? await connection.refresh(
            load: { try await $0.request(method: "workspace.list", paramsJson: "{}") },
            show: { text -> [Alert] in
                let json = JSON.object(text)
                monos = (json["monos"] as? [[String: Any]] ?? []).compactMap(MonoCard.init)
                sessions = (json["sessions"] as? [[String: Any]] ?? []).compactMap(SessionCard.init).sorted { $0.updatedAt > $1.updatedAt }
                let previous = lastWorkspaceJson
                lastWorkspaceJson = text
                guard let previous else { return [] }
                return workspaceAlerts(previousJson: previous, nextJson: text).filter { alert in
                    (alert.id != visibleChat?.id || UIApplication.shared.applicationState != .active) && (alert.kind != .finished || prefs.notifyFinished)
                }
            },
            post: { alert, ticket in
                await notifications.post(alert, model: self) { self.connection.isCurrent(ticket) }
            }
        )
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
