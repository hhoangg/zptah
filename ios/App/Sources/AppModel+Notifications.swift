import Foundation
import UIKit
import UserNotifications
import ZptahShared
import ZptahUI
import ZptahWire

/// A reply typed in a notification that did not go.
struct KeptReply: Equatable {
    let desktopId: String
    let chat: ChatRef
    let text: String
}

/// Where a notification or a Live Activity button wants to go, until a screen can take it there.
enum PendingOpen: Equatable {
    case notification(NotificationPayload)
    case activity(ActivityLink)
    /// Unreadable: the notification settings.
    case settings

    var desktopId: String? {
        switch self {
        case .notification(let payload): payload.desktopId
        case .activity(let link): link.desktopId
        case .settings: nil
        }
    }
}

/// What the link of an action says, from any thread.
final class ActionEvents: LinkListener, @unchecked Sendable {
    private let lock = NSLock()
    private var _status: LinkStatus = .connecting
    private var _state: [String: Any]?
    private var _online = true

    var status: LinkStatus { lock.withLock { _status } }
    var state: [String: Any]? { lock.withLock { _state } }
    var online: Bool { lock.withLock { _online } }

    func onStatus(status: LinkStatus) { lock.withLock { _status = status } }
    func onState(stateJson: String) { let state = JSON.object(stateJson); lock.withLock { _state = state } }
    func onWatchFrame(rid: UInt32, frameJson: String) {}
    func onWatchClosed(rid: UInt32, error: String?) {}
    func onPresence(online: Bool) { lock.withLock { _online = online } }
}

/// The computer an action goes to, over a link that is up.
@MainActor
final class LinkActionComputer: ActionComputer {
    let canControl: Bool
    let remoteApprovals: Bool
    private let send: (String, [String: Any], String) async throws -> [String: Any]
    private let done: () -> Void

    init(canControl: Bool, remoteApprovals: Bool, send: @escaping (String, [String: Any], String) async throws -> [String: Any], done: @escaping () -> Void) {
        self.canControl = canControl
        self.remoteApprovals = remoteApprovals
        self.send = send
        self.done = done
    }

    func request(_ method: String, _ params: [String: Any], command: String) async throws -> [String: Any] {
        do { return try await send(method, params, command) } catch { throw Self.failure(error) }
    }

    func mayAllow(_ approval: [String: Any]) -> Bool { approvalCanAllow(approvalJson: JSON.text(approval)) }
    func close() { done() }

    static func failure(_ error: Error) -> ActionFailure {
        switch error {
        case let failure as ActionFailure: failure
        case LinkError.NotReady, LinkError.TooLarge, LinkError.MethodNotAllowed, LinkError.Invalid: .notSent
        case LinkError.Desktop(let message, _, _) where CommandIds.isNotAnswered(message): .unknown
        case LinkError.Desktop(_, let code?, _) where code == "timeout": .unknown
        case LinkError.Desktop(let message, let code, _): .refused(code: code ?? "", message: message)
        default: .unknown
        }
    }
}

extension AppModel {
    /// Of the computer's four per phone, beside the app's link and the share sheet's.
    static var maxActionLinks: Int { 2 }

    // MARK: Actions

    /// One button of a notification: sent to the computer of the payload, once. `nil` when there is nothing to say.
    func performAction(_ button: String, _ payload: NotificationPayload, typed: String?) async -> NotificationPayload.Result? {
        let turn = accountTurn
        let result = await actionRunner.run(button, payload, typed: typed) { turn == accountTurn && signedIn }
        if let result, result.state == .stopped, let text = result.text, turn == accountTurn { keep(reply: text, desktopId: payload.desktopId, chat: payload.chat) }
        // That request is over: the next one of the chat is news, even if the list never showed it as not waiting.
        if let result, turn == accountTurn, payload.kind != .finished, [.allowed, .denied, .paymentDenied, .answered, .alreadyAnswered, .tooLate].contains(result.state) {
            announced[NotificationCenterBridge.identifier(payload.desktopId, payload.conversationId, asks: true)] = payload.requestId
        }
        return result
    }

    /// The link of the app when it is to that computer and up, or a short one of its own.
    func actionComputer(_ desktopId: String) async throws -> any ActionComputer {
        guard signedIn else { throw ActionFailure.signedOut }
        let turn = accountTurn
        if currentDesktop?.id == desktopId, let link {
            link.wake()
            try await wait { self.confirmed }
            guard turn == accountTurn, currentDesktop?.id == desktopId else { throw ActionFailure.notSent }
            guard desktopOnline else { throw ActionFailure.offline }
            return LinkActionComputer(canControl: canControl, remoteApprovals: remoteApprovals, send: { [weak self] method, params, command in
                guard let self, self.accountTurn == turn, self.currentDesktop?.id == desktopId, let link = self.link else { throw ActionFailure.notSent }
                return try await self.request(method, params, over: link, desktopId: desktopId, commandId: command)
            }, done: {})
        }
        // A button never pins a key: only a computer this phone has connected to before is answered.
        guard (try? secrets.pin(desktopId)) != nil else { throw ActionFailure.noAccess }
        // Before the link is noted down: learning whose phone this is clears what was kept for nobody known.
        do { try await ensureDevice() } catch { throw ActionFailure.offline }
        // The computer keeps few sessions per phone and drops the quietest one for a new one.
        try await wait { self.actionLinks.count < Self.maxActionLinks }
        let events = ActionEvents()
        let connection = makeConnection(beside: true) { _ in events }
        let id = UUID()
        actionLinks[id] = connection
        let close = { [weak self] in
            connection.close()
            self?.actionLinks[id] = nil
        }
        do {
            var outcome: LinkConnection<LinkClient>.Outcome?
            await connection.open(desktopId) { outcome = $0 }
            switch outcome {
            case .connected: break
            case .signedOut: throw ActionFailure.signedOut
            case .revoked, .phoneUnknown:
                lostAccess(desktopId)
                throw ActionFailure.noAccess
            case .keyChanged, .badDirectory: throw ActionFailure.noAccess
            case .failed(let error as APIError) where error.needsLogin: sessionLost(); throw ActionFailure.signedOut
            case .failed(let error as APIError) where ["not_found", "forbidden", "blocked"].contains(error.code): throw ActionFailure.noAccess
            case .failed, nil: throw ActionFailure.offline
            }
            try await wait {
                switch events.status {
                case .confirmed, .stopped, .needsLogin, .offline, .pending: true
                default: false
                }
            }
            noteAccess(events.status, desktopId)
            guard case .confirmed(let permission) = events.status, events.online, let link = connection.link else {
                if case .needsLogin = events.status { throw ActionFailure.signedOut }
                if case .stopped = events.status { throw ActionFailure.noAccess }
                throw ActionFailure.offline
            }
            // The computer says what it can do right after it confirms.
            try? await wait(upTo: .seconds(1)) { events.state != nil }
            let capabilities = events.state?["capabilities"] as? [String]
            guard turn == accountTurn else { throw ActionFailure.signedOut }
            return LinkActionComputer(canControl: permission == "control", remoteApprovals: capabilities.map { $0.contains("approvals") } ?? true, send: { [weak self] method, params, command in
                guard let self, self.accountTurn == turn else { throw ActionFailure.notSent }
                return try await self.request(method, params, over: link, desktopId: desktopId, commandId: command)
            }, done: close)
        } catch {
            close()
            throw error
        }
    }

    /// Until `ready`, or `ActionFailure.offline` after the time an action has.
    private func wait(upTo time: Duration? = nil, _ ready: () -> Bool) async throws {
        let end = ContinuousClock.now + (time ?? actionTimeout)
        while !ready() {
            guard ContinuousClock.now < end else { throw ActionFailure.offline }
            try await Task.sleep(for: .milliseconds(100))
        }
    }

    // MARK: What a notification says

    /// Built from what the computer says now, so the words are those a button would answer. Nothing it does not say is
    /// filled in.
    func payload(for alert: Alert, desktop: Desktop) async -> NotificationPayload {
        let workspace = lastWorkspaceJson.map { Wire.workspace(JSON.object($0)) }
        let isMono = alert.target == "mono"
        let chat = ChatRef(isMono ? .mono : .session, id: alert.id, title: alert.title)
        var payload = NotificationPayload(kind: alert.kind == .finished ? .finished : alert.kind == .question ? .question : .approval, desktopId: desktop.id, desktopName: desktop.name, chat: chat)
        payload.at = Date().timeIntervalSince1970 * 1000
        payload.asker = isMono ? alert.title : nil
        payload.project = workspace?.sessions.first { $0.id == alert.id }.map(\.project).flatMap { $0.isEmpty ? nil : $0 }
        switch alert.kind {
        case .finished: break
        case .approval:
            let read = try? await request("conversation.read", ["conversationId": payload.conversationId])
            if let first = (read?["approvals"] as? [[String: Any]])?.first, let id = first["requestId"] as? String {
                payload.requestId = id
                payload.label = first["label"] as? String
                payload.detail = first["detail"] as? String
                // Cut by the computer, or one it does not take an Allow for: never allowable.
                payload.truncated = first["truncated"] as? Bool == true || !approvalCanAllow(approvalJson: JSON.text(first))
                payload.risk = ApprovalRequest.Risk.wire(first["risk"]) ?? .high
            } else if isMono, let cards = try? await request("mono.browserApprovals", ["monoId": alert.id]),
                      let card = Wire.browserApprovals(cards, chat: chat, asker: alert.title).cards.first {
                payload.kind = .browser
                payload.requestId = card.id
                payload.label = card.headline
                payload.detail = ([card.site] + card.lines).joined(separator: "\n")
                payload.risk = card.risk
                payload.money = card.isAboutMoney
            }
        case .question:
            let read = try? await request("conversation.read", ["conversationId": payload.conversationId])
            guard let question = read?["question"] as? [String: Any], let id = question["requestId"] as? Int,
                  let all = question["questions"] as? [[String: Any]], let first = all.first,
                  let questionId = first["id"] as? String, let prompt = first["prompt"] as? String else { break }
            payload.requestId = String(id)
            let offered = first["options"] as? [Any] ?? []
            let options = offered.compactMap { value -> NotificationPayload.Option? in
                guard let o = value as? [String: Any] else { return nil }
                guard let oid = o["id"] as? String, let label = o["label"] as? String else { return nil }
                return .init(id: oid, label: label)
            }
            payload.question = .init(id: questionId, prompt: prompt, options: options, allowCustom: first["allowCustom"] as? Bool == true,
                                     multiSelect: first["multiSelect"] as? Bool == true, count: all.count, partial: options.count < offered.count)
        }
        return payload
    }

    /// A chat that waited before and waits now says nothing about which request it is: it is read, and a new one
    /// is announced. After a start, what is still on the lock screen is checked against what waits.
    func followRequests() async {
        guard let desktop = currentDesktop, confirmed, lastWorkspaceJson != nil else { return }
        let turn = accountTurn
        let delivered = await notifications.shelf.delivered()
        guard turn == accountTurn, currentDesktop?.id == desktop.id else { return }
        var waiting: [String: SessionCard] = [:]
        for card in sessions where card.waiting != nil {
            let target = ChatTarget(kind: card.monoId == nil ? "session" : "mono", id: card.monoId ?? card.id, title: card.title)
            waiting[NotificationCenterBridge.identifier(desktop.id, target.conversationId, asks: true)] = card
        }
        let asks = { (identifier: String) in identifier.hasPrefix("\(desktop.id):") && identifier.hasSuffix(":ask") }
        let gone = delivered.map(\.identifier).filter { asks($0) && waiting[$0] == nil }
        if !gone.isEmpty { notifications.shelf.removeDelivered(gone) }
        for key in announced.keys where asks(key) && waiting[key] == nil { announced[key] = nil }
        for notification in delivered where waiting[notification.identifier] != nil && announced[notification.identifier] == nil {
            announced[notification.identifier] = notification.requestId
        }
        guard prefs.alertsOn, !prefs.alertsPaused, prefs.notifyAsks else { return }
        for (identifier, card) in waiting {
            let mono = card.monoId != nil
            let target = ChatTarget(kind: mono ? "mono" : "session", id: card.monoId ?? card.id, title: card.title)
            guard let id = await pendingRequest(target, asks: card.waiting), turn == accountTurn, currentDesktop?.id == desktop.id else { continue }
            guard let known = announced[identifier] else { announced[identifier] = id; continue }
            guard known != id else { continue }
            announced[identifier] = id
            // In front of the person it needs no alert, and the one of the request before is out of date.
            guard target.id != visibleChat?.id || UIApplication.shared.applicationState != .active else {
                notifications.shelf.removeDelivered([identifier])
                continue
            }
            let alert = Alert(kind: card.waiting == "question" ? .question : .approval, target: target.kind, id: target.id, title: card.title)
            await notifications.post(alert, model: self) { turn == accountTurn && currentDesktop?.id == desktop.id }
        }
    }

    /// The id of what a chat waits on now, chosen as `payload` chooses it: another choice would look like a new
    /// request on every read.
    private func pendingRequest(_ target: ChatTarget, asks: String?) async -> String? {
        guard let read = try? await request("conversation.read", ["conversationId": target.conversationId]) else { return nil }
        if asks == "question" { return ((read["question"] as? [String: Any])?["requestId"] as? Int).map(String.init) }
        if let id = (read["approvals"] as? [[String: Any]])?.first?["requestId"] as? String { return id }
        guard target.kind == "mono", let cards = try? await request("mono.browserApprovals", ["monoId": target.id]) else { return nil }
        return (cards["cards"] as? [[String: Any]])?.first?["id"] as? String
    }

    /// Takes back the alerts of requests that do not wait any more.
    func removeAnswered(previous: String, next: String) {
        guard let desktop = currentDesktop else { return }
        let waiting = { (text: String) in
            Set((JSON.object(text)["sessions"] as? [[String: Any]] ?? []).compactMap(SessionCard.init).filter { $0.waiting != nil }.map { card in
                ChatTarget(kind: card.monoId == nil ? "session" : "mono", id: card.monoId ?? card.id, title: "").conversationId
            })
        }
        let gone = waiting(previous).subtracting(waiting(next))
        guard !gone.isEmpty else { return }
        notifications.shelf.removeDelivered(gone.map { NotificationCenterBridge.identifier(desktop.id, $0, asks: true) })
    }

    // MARK: Live Activities

    /// A turn of a session started here gets a Live Activity (S273).
    func turnStarted(sessionId: String, title: String, project: String?) {
        guard signedIn, shared.showActivities, let desktop = currentDesktop else { return }
        activities.start(TurnActivity(desktopId: desktop.id, desktopName: desktop.name, target: "session", chatId: sessionId, title: title, project: project))
    }

    func followActivities() async {
        guard let desktop = currentDesktop else { return }
        let running = activities.host.current.filter { $0.turn.desktopId == desktop.id }
        guard !running.isEmpty else { return }
        let turn = accountTurn
        var questions: [String: String] = [:]
        for activity in running where sessions.first(where: { $0.id == activity.turn.chatId })?.waiting == "question" {
            let read = try? await request("conversation.read", ["conversationId": activity.turn.chatId])
            let asked = (read?["question"] as? [String: Any])?["questions"] as? [[String: Any]]
            questions[activity.turn.chatId] = asked?.first?["prompt"] as? String
        }
        guard turn == accountTurn, currentDesktop?.id == desktop.id else { return }
        activities.follow(desktopId: desktop.id, sessions: sessions, questions: questions)
    }

    // MARK: Opening

    /// A tap on a notification (S225). `nil` is one this app cannot read.
    func openNotification(_ payload: NotificationPayload?) async {
        // The reply it could not send, also after the app was closed meanwhile.
        if signedIn, let payload, payload.result?.state == .stopped, let text = payload.result?.text { keep(reply: text, desktopId: payload.desktopId, chat: payload.chat) }
        await open(pending: payload.map(PendingOpen.notification) ?? .settings)
    }

    /// Kept until a screen takes it, also over a sign-in: then the same place opens, if the computer is the account's.
    func open(pending: PendingOpen) async {
        pendingOpen = pending
        await resumePending()
    }

    func resumePending() async {
        guard signedIn, let pending = pendingOpen, let id = pending.desktopId, currentDesktop?.id != id else { return }
        openedLast = true
        let turn = accountTurn
        if !desktops.contains(where: { $0.id == id }) { await loadDesktops() }
        guard turn == accountTurn, pendingOpen == pending else { return }
        guard let desktop = desktops.first(where: { $0.id == id }) else {
            pendingOpen = nil
            // The list of computers is the safe place for one the account does not have.
            disconnect()
            currentDesktop = nil
            error = "That notification is from a computer this account does not have."
            return
        }
        if currentDesktop?.id != id { switchTo(desktop) }
    }
}
