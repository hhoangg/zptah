import Foundation
import SwiftUI
import UIKit
import ZptahShared
import ZptahUI

/// JSON helpers: the Rust core passes JSON text across the boundary.
enum JSON {
    static func object(_ text: String) -> [String: Any] { (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] ?? [:] }
    static func array(_ text: String) -> [[String: Any]] { (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [[String: Any]] ?? [] }
    /// Keys are sorted, so the same call gives the same text again (`CommandIds`).
    static func text(_ value: Any) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: value, options: .sortedKeys) else { return "{}" }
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

    func onStatus(status: LinkStatus) {
        deliver {
            $0.linkStatus = status
            if case .needsLogin = status { $0.sessionLost() }
            if case .confirmed(let permission) = status, let id = $0.currentDesktop?.id { $0.shared.setControl(permission == "control", id) }
            if let id = $0.currentDesktop?.id { $0.noteAccess(status, id) }
        }
    }
    func onState(stateJson: String) { deliver { $0.desktopState = JSON.object(stateJson) } }
    func onWatchFrame(rid: UInt32, frameJson: String) { deliver { $0.watchFrame(rid: rid, json: frameJson) } }
    func onWatchClosed(rid: UInt32, error: String?) { deliver { $0.watchClosed(rid: rid, error: error) } }
    func onPresence(online: Bool) { deliver { $0.desktopOnline = online } }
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

    @Published var signedIn = SessionCookie.value(for: Preferences.storedBaseURL) != nil {
        didSet { syncKeepAlive() }
    }
    /// What the sign-in page has to say about the sign-out that led to it.
    @Published var signInNotice: String?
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
    /// A chat to open from a deep link.
    @Published var pendingRoute: ChatTarget?
    /// A notification tap or a Live Activity button, until a screen takes it.
    @Published var pendingOpen: PendingOpen?
    /// A link of this app that leads nowhere was opened.
    @Published var unknownLink = false
    @Published var deviceFingerprint: String?

    /// As the account says it, for the Settings row.
    @Published var invitesLeft: Int?

    /// A screen to open from a widget or the share sheet.
    @Published var pendingScreen: AppScreen?

    /// What the extensions have of the account.
    var mirror = ExtensionMirror()
    /// The computers were read at least once since signing in, so an empty list means there are none.
    private(set) var desktopsRead = false

    /// What other parts keep for the account; see `clearAccount()`.
    let accountData = AccountData()
    private let commandIds = CommandIds()
    /// Changes when the account is cleared: an answer to a question asked before is dropped.
    private(set) var accountTurn = 0
    /// The computer shown last was opened by itself once, or the user picked one.
    var openedLast = false
    /// What the app and its extensions share.
    let shared = SharedState()
    let activities = LiveActivities()
    /// Links opened for a button of a notification, until it is answered.
    var actionLinks: [UUID: LinkConnection<LinkClient>] = [:]
    /// The request last announced or answered of each "ask" notification. The list only says that a chat waits, so
    /// this is how its next request is noticed.
    var announced: [String: String] = [:]
    /// Replies typed in a notification that no stopped instance took, until their chat has them in its box.
    @Published private(set) var keptReplies: [KeptReply] = []

    func keep(reply text: String, desktopId: String, chat: ChatRef) {
        guard !keptReplies.contains(where: { $0.desktopId == desktopId && $0.chat.id == chat.id }) else { return }
        keptReplies.append(KeptReply(desktopId: desktopId, chat: chat, text: text))
    }

    func takeKeptReplies(_ desktopId: String) -> [KeptReply] {
        let taken = keptReplies.filter { $0.desktopId == desktopId }
        if !taken.isEmpty { keptReplies.removeAll { $0.desktopId == desktopId } }
        return taken
    }
    var actionTimeout: Duration = .seconds(12)
    /// How long "Allowed once" and the like stay.
    var resultLifetime: Duration = .seconds(4)
    private(set) lazy var actionRunner = NotificationActionRunner { [unowned self] in try await self.actionComputer($0) }

    /// The tests put a link here that they control.
    var makeLink: (LinkConfig, LinkListener) throws -> LinkClient = { try LinkClient.connect(config: $0, listener: $1) }
    /// The link of a notification button. The computer keeps one session per device and channel, so it takes a channel
    /// of its own: on the app's channel it would end the app's link or that of another button in mid-answer.
    var makeActionLink: (LinkConfig, LinkListener) throws -> LinkClient = { try LinkClient.connectBeside(config: $0, listener: $1) }
    private(set) lazy var connection = makeConnection { [unowned self] in LinkEvents(model: self, ticket: $0) }
    var link: LinkClient? { connection.link }
    var secrets = PhoneSecrets(store: Keychain())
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
        syncKeepAlive()
        if let key = try? secrets.store.read(KeychainKey.devicePrivateKey), let pub = try? devicePublicKey(privateKey: key) {
            deviceFingerprint = keyFingerprint(publicKey: pub)
        }
        // What an earlier run left in the share folder.
        ShareFile.clear()
        accountData.onClear("marks") { LocalMarks().clear() }
        accountData.onClear("kept replies") { [weak self] in self?.keptReplies = [] }
        accountData.onClear("shared files") { ShareFile.clear() }
        accountData.onClear("notifications") { [notifications] in notifications.removeAll() }
        accountData.onClear("chat backgrounds") { ChatBackgrounds.shared.clear() }
        accountData.onClear("shared with extensions") { [weak self] in self?.mirror.wipe() }
        // The Keychain outlives a removed app: a ticket of an earlier install goes before anything can read it.
        if !signedIn { mirror.wipe() }
        mirror.retryRemoval()
        accountData.onClear("shared flags") { [shared] in shared.clear() }
        accountData.onClear("live activities") { [activities] in activities.endAll() }
        accountData.onClear("action links") { [weak self] in
            self?.actionLinks.values.forEach { $0.close() }
            self?.actionLinks = [:]
            self?.actionRunner.reset()
            self?.announced = [:]
        }
        if signedIn { shared.signedIn = true }
        // Here, not where a computer is opened: a session can end before one was.
        accountData.onClear("session defaults") { SessionDefault.clear() }
    }

    // MARK: The account

    /// Removes everything of the account from this phone. The one way there: signing out, a session the server ended,
    /// and another user signing in all come here. A part that keeps something registers with `accountData`.
    /// The device key and the pinned computer keys stay, or signing out would be a way around the changed-key check.
    /// What was typed and not sent, by computer. It stays while the account does.
    private var shelves: [String: WritingShelf] = [:]

    func shelf(_ desktopId: String) -> WritingShelf {
        if let held = shelves[desktopId] { return held }
        let new = WritingShelf()
        shelves[desktopId] = new
        return new
    }

    func clearAccount() {
        shelves = [:]
        accountTurn += 1
        disconnect()
        currentDesktop = nil
        desktops = []
        pendingRoute = nil
        pendingScreen = nil
        desktopsRead = false
        pendingOpen = nil
        unknownLink = false
        visibleChat = nil
        needsCodes = false
        invitesLeft = nil
        error = nil
        prefs.lastDesktopId = nil
        clearKept()
    }

    /// The stored part of `clearAccount()`.
    private func clearKept() {
        prefs.deviceId = nil
        prefs.owner = nil
        prefs.lostAccess = []
        commandIds.clear()
        accountData.clear()
    }

    /// Everything kept belongs to `user` from here on. What another user, or nobody known, left behind goes first.
    func adopt(user: String) {
        guard prefs.owner != user else { shared.signedIn = true; return }
        if prefs.owner != nil { clearAccount() } else { clearKept() }
        prefs.owner = user
        shared.signedIn = true
    }

    /// The signed-in user, asked from the server unless it is known.
    private func identify() async throws {
        guard prefs.owner == nil else { return }
        let turn = accountTurn
        let me = try await api.me()
        guard turn == accountTurn else { throw CancellationError() }
        try adopt(me)
    }

    private func adopt(_ me: [String: Any]) throws {
        guard let user = me["user"] as? [String: Any], let id = user["id"] as? String else {
            throw APIError(status: 0, code: "invalid", message: "Unexpected account answer")
        }
        adopt(user: id)
        if let handle = user["handle"] as? String { prefs.lastHandle = handle }
    }

    // MARK: Sign-in and device

    func signIn() async {
        busy = true; error = nil; signInProblem = nil; signInNotice = nil
        defer { busy = false }
        do {
            try await PasskeySignIn().signIn(api: api)
            signedIn = true
            signedOut = false
            try await ensureDevice()
            await loadDesktops()
            await resumePending()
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

    /// Whether new recovery codes are due.
    private func checkRecoveryCodes(_ me: [String: Any]) {
        let due = me["recoveryAckAt"] is NSNull || (me["recoveryCodesLeft"] as? Int).map { $0 <= 2 } == true
        if me["recoveryOnly"] as? Bool != true, needsCodes != due { needsCodes = due }
    }

    /// The server no longer takes this session.
    func sessionLost() {
        guard signedIn else { return }
        clearAccount()
        signedOut = true
        signedIn = false
    }

    func signOut() async {
        await signOut(from: api)
    }

    /// Signs out of `server` (the one that issued the cookie), not whatever `prefs.baseURL` says by then.
    private func signOut(from server: WorkerAPI) async {
        let deviceId = prefs.deviceId
        let cookie = server.takeCookie()
        clearAccount()
        prefs.lastHandle = nil
        signedOut = false
        signedIn = false
        if await server.logout(cookie: cookie, deviceId: deviceId) == false {
            signInNotice = "Signed out on this phone. The server could not be told, so your account may still list this phone as signed in. Sign it out under Security."
        }
    }

    /// Signs out of the current server first, then switches. The old cookie is only ever sent to the old server.
    func switchServer(to url: String) async {
        guard url != prefs.baseURL else { return }
        let old = api
        await signOut(from: old)
        prefs.baseURL = url
    }

    /// Makes this phone a new device: another key, no server id, no pinned computers, signed out. Every computer has to
    /// confirm it again. The pins only ever go this way.
    func forgetPhone() async {
        let old = api
        let id = prefs.deviceId
        disconnect()
        // The share sheet's copy of the key and the session goes first: what follows can fail halfway.
        mirror.dropTicket()
        do { try secrets.forgetPhone() } catch { self.error = error.localizedDescription; return }
        prefs.deviceId = nil
        deviceFingerprint = nil
        // The server wants a recent sign-in for this; without one the old entry stays in the account's device list.
        var listed = false
        if let id { do { try await old.forgetDevice(id) } catch { listed = (error as? APIError)?.status != 404 } }
        await signOut(from: old)
        if listed {
            signInNotice = [signInNotice, "This phone was forgotten here, but your account still lists it. Remove it in the web app under Devices."]
                .compactMap { $0 }.joined(separator: " ")
        }
    }

    /// Creates the device key once (Keychain, this device only) and registers its public half with the Worker.
    func ensureDevice() async throws {
        // An id kept for nobody known may be another user's, which the server does not take from this one.
        try await identify()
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
            let server = api
            var turn = accountTurn
            // A failed question about the account keeps the user in the app.
            async let asked = try? server.me()
            let listed = try await server.desktops()
            let me = await asked
            guard turn == accountTurn else { return }
            if let me {
                try adopt(me)
                turn = accountTurn
                checkRecoveryCodes(me)
                invitesLeft = me["invitesLeft"] as? Int
            }
            desktops = listed
            desktopsRead = true
            error = nil
            shareWithExtensions()
            openLast()
        } catch let e as APIError where e.needsLogin {
            if api.cookie == nil { sessionLost() }
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// Goes back to the computer shown last, once after the app started.
    private func openLast() {
        guard !openedLast, !needsCodes else { return }
        openedLast = true
        guard currentDesktop == nil, let last = desktops.first(where: { $0.id == prefs.lastDesktopId }) else { return }
        switchTo(last)
    }

    // MARK: The extensions

    /// Gives the share sheet what it needs to send: only for a signed-in account, and only computers whose key is
    /// pinned here.
    func shareWithExtensions() {
        guard signedIn, desktopsRead, let owner = prefs.owner, let device = prefs.deviceId, let cookie = api.cookie,
              let key = try? secrets.store.read(KeychainKey.devicePrivateKey) else { return }
        let computers = desktops.compactMap { desktop -> ShareTicket.Computer? in
            guard !prefs.lostAccess.contains(desktop.id), let pin = (try? secrets.pin(desktop.id)) ?? nil else { return nil }
            return ShareTicket.Computer(id: desktop.id, name: desktop.name, publicKey: pin)
        }
        mirror.write(ShareTicket(server: prefs.baseURL, userId: owner, deviceId: device, cookie: cookie, privateKey: key,
                                 computers: computers, lastDesktopId: prefs.lastDesktopId))
        publishWidgets()
    }

    // MARK: Access

    /// Takes everything of a computer off the home and lock screen and out of the share sheet. It stays listed by the
    /// account and pinned here, so only this says that it must not be shown.
    func lostAccess(_ desktopId: String) {
        if !prefs.lostAccess.contains(desktopId) { prefs.lostAccess.append(desktopId) }
        shared.setControl(false, desktopId)
        mirror.forget(desktopId)
        activities.host.dismiss { $0.desktopId == desktopId }
        let prefix = "\(desktopId):"
        for key in announced.keys where key.hasPrefix(prefix) { announced[key] = nil }
        let turn = accountTurn
        Task {
            let shown = await notifications.shelf.delivered().map(\.identifier).filter { $0.hasPrefix(prefix) }
            if turn == accountTurn, prefs.lostAccess.contains(desktopId), !shown.isEmpty { notifications.shelf.removeDelivered(shown) }
        }
    }

    /// What a link's status says about the access to its computer.
    func noteAccess(_ status: LinkStatus, _ desktopId: String) {
        switch status {
        case .confirmed where prefs.lostAccess.contains(desktopId):
            // It confirmed the phone again.
            prefs.lostAccess.removeAll { $0 == desktopId }
            shareWithExtensions()
        case .stopped(let reason, _) where ["revoked", "phone_unknown", "403", "4003"].contains(reason): lostAccess(desktopId)
        default: break
        }
    }

    /// Only the open computer is followed, so the activities of one that was left would stay as they are.
    private func leaveActivities(for desktopId: String?) {
        activities.host.dismiss { $0.desktopId != desktopId }
    }

    // MARK: Link

    /// `listener` hears the link; the app's own link reports to the model.
    func makeConnection(beside: Bool = false, listener: @escaping (LinkConnection<LinkClient>.Ticket) -> LinkListener) -> LinkConnection<LinkClient> {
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
                return try (beside ? self.makeActionLink : self.makeLink)(LinkConfig(
                    baseUrl: self.prefs.baseURL,
                    desktopId: desktopId,
                    deviceId: device.id,
                    desktopPublicKey: key.publicKey,
                    devicePrivateKey: device.privateKey,
                    deviceName: "zptah on \(UIDevice.current.model)",
                    userAgent: "zptah-ios/\(Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0") (iOS \(UIDevice.current.systemVersion))",
                    sessionCookie: device.cookie
                ), listener(ticket))
            },
            close: { $0.close() }
        ))
    }

    func open(_ desktop: Desktop) async {
        disconnect()
        leaveActivities(for: desktop.id)
        currentDesktop = desktop
        prefs.lastDesktopId = desktop.id
        linkStatus = .connecting
        await connection.open(desktop.id) { outcome in
            switch outcome {
            case .connected:
                startPolling()
                shareWithExtensions()
            case .signedOut: sessionLost()
            case .revoked:
                lostAccess(desktop.id)
                linkStatus = .stopped(reason: "revoked", message: "This phone lost its access to the computer.")
            case .phoneUnknown:
                lostAccess(desktop.id)
                linkStatus = .stopped(reason: "phone_unknown", message: "This phone was removed from your account.")
            case .keyChanged(let pinned, let now):
                changedKey = (pinned.map { keyFingerprint(publicKey: $0) } ?? "", keyFingerprint(publicKey: now))
                linkStatus = .stopped(reason: "key_changed", message: "This desktop's key changed since you first connected, so the app does not connect to it. Check its code on the computer first.")
            case .badDirectory:
                linkStatus = .stopped(reason: "bad_directory", message: "The server sent a desktop key that does not match its fingerprint.")
            case .failed(let e as APIError) where e.needsLogin: sessionLost()
            case .failed(let e as APIError) where e.code == "not_found" || e.code == "forbidden": linkStatus = .stopped(reason: "404", message: e.message)
            case .failed(let e as APIError) where e.code == "blocked": linkStatus = .stopped(reason: "4011", message: e.message)
            case .failed(let error): linkStatus = .stopped(reason: "connect", message: error.localizedDescription)
            }
        }
    }

    func disconnect() {
        pollTask?.cancel(); pollTask = nil
        connection.close()
        watches.reset()
        lastWorkspaceJson = nil
        workspaceAt = nil
        workspaceFailed = false
        monos = []; sessions = []
        // What the last computer said about itself is not true for the next one.
        desktopState = [:]
        desktopOnline = true
        changedKey = nil
        errorLog = []
        gitResumes = false
    }

    /// The open computer got a new name or look; the link stays.
    func renamed(_ desktop: Desktop) {
        if currentDesktop?.id == desktop.id { currentDesktop = desktop }
    }

    /// Leaves the computer shown. With `next`, opens that one at once.
    func switchTo(_ next: Desktop?) {
        disconnect()
        leaveActivities(for: next?.id)
        currentDesktop = next
        openedLast = true
        linkStatus = .connecting
        // Not tied to the screen that asked: that one goes away.
        guard let next else { return }
        let turn = accountTurn
        Task {
            // Another one was picked, or the user signed out, before this task got its turn.
            guard currentDesktop?.id == next.id, turn == accountTurn else { return }
            await open(next)
        }
    }

    /// After this phone lost its access: it becomes a new device (another key, registered anew) and asks again. Every
    /// computer has to confirm it anew. Their pinned keys stay, so a changed one is still noticed.
    func askAgain(_ desktop: Desktop) async {
        let server = api
        let old = prefs.deviceId
        let turn = accountTurn
        disconnect()
        do { try secrets.dropDeviceKey() } catch {
            linkStatus = .stopped(reason: "connect", message: error.localizedDescription)
            return
        }
        mirror.dropTicket()
        prefs.deviceId = nil
        deviceFingerprint = nil
        linkStatus = .connecting
        // The server takes this only soon after a sign-in; otherwise the old entry stays in the account's list.
        if let old { try? await server.forgetDevice(old) }
        if turn == accountTurn, currentDesktop?.id == desktop.id { switchTo(desktop) }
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
            try secrets.savePin(desktop.id, entry.key)
            return .verified
        } catch let e as APIError where e.code == "not_found" || e.code == "forbidden" {
            return .notFound
        } catch {
            return .unreachable
        }
    }

    func request(_ method: String, _ params: [String: Any]) async throws -> [String: Any] {
        guard let link, let desktop = currentDesktop else { throw LinkError.NotReady }
        return try await request(method, params, over: link, desktopId: desktop.id)
    }

    /// `commandId` is the caller's own for a change it names itself (a notification decision); none is held for it.
    func request(_ method: String, _ params: [String: Any], over link: LinkClient, desktopId: String, commandId: String? = nil) async throws -> [String: Any] {
        let text = JSON.text(params)
        if let commandId, keepsCommandId(method: method) {
            do { return JSON.object(try await link.request(method: method, paramsJson: text, commandId: commandId)) } catch {
                noteFailure(method, error)
                throw error
            }
        }
        guard keepsCommandId(method: method) else {
            do { return JSON.object(try await link.request(method: method, paramsJson: text, commandId: nil)) } catch {
                noteFailure(method, error)
                throw error
            }
        }
        let command = commandIds.command(desktopId: desktopId, method: method, params: text)
        let answer: [String: Any]
        do {
            answer = JSON.object(try await link.request(method: method, paramsJson: text, commandId: command.id))
            commandIds.answered(command, method: method, reply: answer)
        } catch {
            noteFailure(method, error)
            if Self.isLost(error) { commandIds.unanswered(command) }
            if case LinkError.Desktop(let message, _, _) = error { commandIds.refused(command, method: method, message: message) }
            throw error
        }
        // A move answered under the id of a lost one can be the computer repeating what it said then, of a move that
        // has failed or been cancelled since: that is no word that one runs now.
        if command.lost, ["cloud.moveToCloud", "cloud.moveToLocal"].contains(method) {
            throw SendRefused(code: "timeout", message: "Could not confirm the move. Check it on the computer.")
        }
        return answer
    }

    /// The call may have reached the computer and its answer not the phone.
    private static func isLost(_ error: Error) -> Bool {
        switch error {
        case LinkError.NotReady: false
        case LinkError.Desktop(let message, let code, _): code == "timeout" || CommandIds.isNotAnswered(message)
        default: true
        }
    }

    /// The pause before a slow Git action is asked about again, and how often it is.
    var gitPollDelay: Duration = .seconds(1)
    var gitRounds = LongCommand.rounds

    /// The computer says whether a branch is detached, so it is one that hands out a Git failure once and then runs
    /// the same command id again, past the commit it already made (hhoangg/zptah#347). An older one keeps a failure
    /// under its id for good.
    var gitResumes = false

    /// `project.gitAction`. The computer answers `pending`, or that it has not answered, while the action runs, and hands
    /// over the result only to the same command id, so it is asked again with that id until there is one. The id of a
    /// commit or push also stays while its answer is missing: the same tap again reads the first run's result and
    /// starts nothing new.
    func gitAction(_ params: [String: Any], staged: Bool = false) async throws -> [String: Any] {
        guard let desktop = currentDesktop else { throw LinkError.NotReady }
        let text = JSON.text(params)
        let action = params["action"] as? String ?? ""
        // A commit that pushes may be tried again after its own commit moved HEAD: that is the same command, sent
        // as first confirmed.
        var same = params
        let resumesPush = gitResumes && action == "commit" && params["push"] as? Bool == true
        if resumesPush { same["expectedHead"] = nil }
        let command = commandIds.command(desktopId: desktop.id, method: "project.gitAction", params: JSON.text(same), tag: action, sending: text) { sent in
            // The commit moved and files are staged: the held id would answer for the old commit and leave these
            // uncommitted. With nothing staged it goes on at the push.
            resumesPush && staged && JSON.object(sent)["expectedHead"] as? String != params["expectedHead"] as? String
        }
        // Running these twice does no harm, and an old answer to them would be wrong on a later tap.
        let repeatable = !["commit", "sync", "pr"].contains(action)
        do {
            let answer = try await LongCommand.finish(
                rounds: gitRounds,
                pause: { try await Task.sleep(for: self.gitPollDelay) },
                stillRunning: Self.isNotAnsweredYet
            ) {
                // Another computer must never get the same action.
                guard self.currentDesktop?.id == desktop.id, let link = self.link else { throw LinkError.SessionEnded }
                let answer = JSON.object(try await link.request(method: "project.gitAction", paramsJson: command.sent, commandId: command.id))
                guard self.currentDesktop?.id == desktop.id else { throw LinkError.SessionEnded }
                return answer
            }
            if answer["pending"] as? Bool != true {
                commandIds.succeeded(command)
                if action != "commit", action != "generate" { commandIds.forgetCommits() }
            } else if repeatable {
                commandIds.succeeded(command)
            }
            return answer
        } catch {
            noteFailure("project.gitAction", error)
            // A commit whose push failed goes on under its id, so nothing is committed twice; unless the computer
            // says it cannot go on from there.
            let resumes = gitResumes && action == "commit" && !Self.cannotResume(error)
            if repeatable || Self.isFinal(error) && !resumes { commandIds.succeeded(command) }
            throw error
        }
    }

    /// How the computer refuses an id for good: it cannot resume its commit (`still_at_commit`), or the branch or
    /// commit is not the one confirmed (`refuse_if_moved`, both in `mobile/project.rs`). The wording is only read
    /// from a computer that sends no code.
    private static func cannotResume(_ error: Error) -> Bool {
        guard case LinkError.Desktop(let message, let code, _) = error else { return false }
        if let code, !code.isEmpty { return code == "commit_already_made" || code == "repository_changed" }
        return message.hasPrefix("The commit was already made") || message.hasPrefix("The repository changed")
    }

    private static func isNotAnsweredYet(_ error: Error) -> Bool {
        guard case LinkError.Desktop(let message, _, _) = error else { return false }
        return CommandIds.isNotAnswered(message)
    }

    /// The computer's own refusal or failure, as opposed to an answer that did not arrive.
    private static func isFinal(_ error: Error) -> Bool {
        guard case LinkError.Desktop(_, let code, _) = error, !isNotAnsweredYet(error) else { return false }
        return !["timeout", "rate_limited", "busy"].contains(code)
    }

    /// The last calls that failed, for a bug report: the time, the method and the computer's error code. No message
    /// and no parameters, which could carry names, paths or text of the user.
    private(set) var errorLog: [String] = []

    private func noteFailure(_ method: String, _ error: Error) {
        let code = if case LinkError.Desktop(_, let code, _) = error, let code { code } else { "failed" }
        let time = Date().formatted(date: .omitted, time: .shortened)
        errorLog = Array((errorLog + ["\(time) \(method) \(code)"]).suffix(20))
    }

    /// What this phone kept about a computer it forgets. Its pinned key stays on purpose.
    func forgetLocal(_ desktopId: String) {
        shelves[desktopId] = nil
        if prefs.lastDesktopId == desktopId { prefs.lastDesktopId = nil }
        SessionDefault.write(SessionDefault(), for: desktopId)
    }

    /// The pinned key of a computer, as it shows it.
    func computerFingerprint(_ desktopId: String) -> String? {
        (try? secrets.pin(desktopId)).flatMap { $0 }.map { keyFingerprint(publicKey: $0) }
    }

    /// `opened` gets the rid before any frame is delivered; returning false stops the watch at once.
    /// `from` is the first turn held, where the view has to start so that none is missing.
    func watch(conversationId: String, tail: Int, from: String?, opened: (UInt32) -> Bool, handler: @escaping (String?, String?) -> Void) async throws {
        guard let link else { throw LinkError.NotReady }
        var params: [String: Any] = ["conversationId": conversationId, "tail": tail, "incremental": true]
        if let from { params["from"] = from }
        let rid = try await link.watch(method: "conversation.watch", paramsJson: JSON.text(params))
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

    /// The computer lists "approvals" among what it can do only while its "Remote approvals" toggle is on.
    var remoteApprovals: Bool {
        let capabilities = desktopState["capabilities"] as? [String]
        return !(confirmed && capabilities.map { !$0.contains("approvals") } == true)
    }

    /// Tells the desktop what is on screen so it does not also push it (and remembers it to skip local alerts).
    func setVisible(_ target: ChatTarget?) {
        visibleChat = target
        link?.sendPresence(kind: target?.kind, id: target?.id)
    }

    // MARK: Workspace polling and local alerts

    func refreshWorkspace() async {
        guard confirmed else { return }
        do { try await connection.refresh(
            load: { try await $0.request(method: "workspace.list", paramsJson: "{}", commandId: nil) },
            show: { text -> [Alert] in
                let json = JSON.object(text)
                monos = (json["monos"] as? [[String: Any]] ?? []).compactMap(MonoCard.init)
                sessions = (json["sessions"] as? [[String: Any]] ?? []).compactMap(SessionCard.init).sorted { $0.updatedAt > $1.updatedAt }
                let previous = lastWorkspaceJson
                lastWorkspaceJson = text
                workspaceAt = Date()
                if workspaceFailed { workspaceFailed = false }
                publishWidgets()
                guard let previous else { return [] }
                removeAnswered(previous: previous, next: text)
                guard prefs.alertsOn, !prefs.alertsPaused else { return [] }
                return workspaceAlerts(previousJson: previous, nextJson: text).filter { alert in
                    (alert.id != visibleChat?.id || UIApplication.shared.applicationState != .active) && (alert.kind == .finished ? prefs.notifyFinished : prefs.notifyAsks)
                }
            },
            post: { alert, ticket in
                await notifications.post(alert, model: self) { self.connection.isCurrent(ticket) }
            }
        )
        await followRequests()
        await followActivities() } catch {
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
        mirror.retryRemoval()
        shareWithExtensions()
        link?.wake()
        Task { await refreshWorkspace() }
    }

    func setKeepAlive(_ on: Bool) {
        objectWillChange.send()
        prefs.keepAlive = on
        syncKeepAlive()
    }

    /// The location updates that keep the app alive run only for a signed-in account that asked for them.
    private func syncKeepAlive() {
        if signedIn, prefs.keepAlive { keepAlive.start() } else { keepAlive.stop() }
    }

    // MARK: Deep links

    func handle(url: URL) {
        if let link = ActivityLink(url) {
            Task { await open(pending: .activity(link)) }
            return
        }
        // A widget or the share sheet names the computer the thing is on.
        if let computer = DeepLinks.computer(of: url), signedIn, computer != currentDesktop?.id {
            var plain = URLComponents(url: url, resolvingAgainstBaseURL: false)
            plain?.query = nil
            if let link = plain?.url { Task { await open(url: link, from: computer) } }
            return
        }
        if let screen = AppScreen(url: url) {
            if signedIn { pendingScreen = screen }
            return
        }
        switch parseDeepLink(url: url.absoluteString) {
        case .session(let id): pendingRoute = ChatTarget(kind: "session", id: id, title: sessions.first { $0.id == id }?.title ?? "Session")
        case .mono(let id): pendingRoute = ChatTarget(kind: "mono", id: id, title: monos.first { $0.id == id }?.name ?? "Mono")
        case nil: if url.scheme == "zptah" { unknownLink = true }
        }
    }

    /// Goes to the computer a link names, then follows the link there. One the account does not have opens nothing.
    func open(url: URL, from id: String) async {
        openedLast = true
        let turn = accountTurn
        if !desktops.contains(where: { $0.id == id }) { await loadDesktops() }
        guard turn == accountTurn, let desktop = desktops.first(where: { $0.id == id }) else { return }
        if currentDesktop?.id != id { switchTo(desktop) }
        handle(url: url)
    }

    // MARK: Answers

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

/// A screen a widget or the share sheet asks for. Only ever a page: nothing is answered or sent by a link.
enum AppScreen: String {
    case home, inbox, sessions, newSession = "new-session", widgetSettings = "widget-settings", pair

    init?(url: URL) {
        guard url.scheme == DeepLinks.scheme, url.path.isEmpty, let host = url.host else { return nil }
        self.init(rawValue: host)
    }
}
