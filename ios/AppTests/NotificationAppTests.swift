import UserNotifications
import XCTest
import ZptahShared
import ZptahUI
@testable import Zptah

private final class FakeShelf: NotificationShelf {
    private(set) var added: [UNNotificationRequest] = []
    private(set) var removed: [String] = []
    private(set) var removedAll = 0
    var onScreen: [(identifier: String, requestId: String?)] = []
    func delivered() async -> [(identifier: String, requestId: String?)] { onScreen }
    func add(_ request: UNNotificationRequest) async { added.append(request) }
    func removeDelivered(_ identifiers: [String]) { removed += identifiers }
    func removeAll() { removedAll += 1 }
}

@MainActor
private final class FakeActivities: ActivityHost {
    var current: [(id: String, turn: TurnActivity, state: TurnActivity.State)] = []
    private(set) var ended: [String: Date?] = [:]
    private(set) var endedAll = 0
    func start(_ turn: TurnActivity, _ state: TurnActivity.State, staleAt: Date) { current.append(("a\(current.count + 1)", turn, state)) }
    func update(_ id: String, _ state: TurnActivity.State, staleAt: Date) { if let at = current.firstIndex(where: { $0.id == id }) { current[at].state = state } }
    func end(_ id: String, _ state: TurnActivity.State, dismissAt: Date?) { ended[id] = dismissAt; current.removeAll { $0.id == id } }
    func endAll() { endedAll += 1; current = [] }
    func dismiss(_ matches: (TurnActivity) -> Bool) { current.removeAll { matches($0.turn) } }
}

/// A Keychain that refuses the next removals.
private final class StuckTickets: TicketStore, @unchecked Sendable {
    var held: ShareTicket?
    var stuck = 0
    func read() throws -> ShareTicket? { held }
    func write(_ ticket: ShareTicket) throws { held = ticket }
    func remove() throws {
        if stuck > 0 { stuck -= 1; throw URLError(.cannotRemoveFile) }
        held = nil
    }
}

@MainActor
final class NotificationAppTests: XCTestCase {
    private var model: AppModel!
    private var links: [FakeLink] = []
    private var appChannel: [FakeLink] = []
    private let server = "https://zptah.test"
    private let key = Data(repeating: 7, count: 32)
    private let activities = FakeActivities()
    private let shelf = FakeShelf()

    override func setUp() async throws {
        FakeServer.reset()
        WorkerAPI.testProtocols = [FakeServer.self]
        for name in ["deviceId", "owner", "lastDesktopId", "lastHandle", "keepAlive", "lostAccess"] { UserDefaults.standard.removeObject(forKey: name) }
        UserDefaults.standard.set(server, forKey: "baseURL")
        for account in try Keychain().accounts() { try Keychain().remove(account) }
        SessionCookie.store("cookie-1", from: server)
        FakeServer.on("GET /api/me", 200, ["user": ["id": "u1", "handle": "u1"], "recoveryAckAt": 1, "recoveryCodesLeft": 10, "recoveryOnly": false])
        FakeServer.on("POST /api/devices", 200, ["deviceId": "device-1"])
        for id in ["A", "B"] {
            FakeServer.on("GET /api/desktops/\(id)", 200, ["publicKey": Base64URL.encode(key), "fingerprint": keyFingerprint(publicKey: key)])
            FakeServer.on("POST /api/desktops/\(id)/grants", 200, ["grant": ["state": "confirmed"]])
        }
        FakeServer.on("GET /api/desktops", 200, ["desktops": [["id": "A", "name": "Mac A"], ["id": "B", "name": "Mac B"]]])
        FakeServer.on("POST /api/auth/logout")
        links = []
        model = AppModel()
        model.activities.host = activities
        model.notifications.shelf = shelf
        model.actionTimeout = .seconds(1)
        appChannel = []
        model.makeActionLink = { [unowned self] config, listener in
            let link = FakeLink(config, listener)
            link.answer("conversation.read", .success(Self.waiting))
            self.links.append(link)
            return link
        }
        // The computer keeps one session per device and channel: a new link on the app's channel ends the one before.
        model.makeLink = { [unowned self] config, listener in
            for old in appChannel { old.answer("session.answerApproval", .failure(LinkError.SessionEnded)) }
            let link = try model.makeActionLink(config, listener) as! FakeLink
            appChannel.append(link)
            return link
        }
        model.shared.clear()
    }

    override func tearDown() async throws {
        model.disconnect()
        model.clearAccount()
        model = nil
        WorkerAPI.testProtocols = []
    }

    private static let waiting = #"{"approvals":[{"requestId":"r1","label":"Edit 1 file","detail":"a.ts","truncated":false,"risk":"low"}]}"#

    private func payload(_ desktop: String) -> NotificationPayload {
        var payload = NotificationPayload(kind: .approval, desktopId: desktop, desktopName: "Mac \(desktop)", chat: ChatRef(.session, id: "s1", title: "One"))
        payload.requestId = "r1"
        payload.risk = .low
        payload.label = "Edit 1 file"
        payload.detail = "a.ts"
        return payload
    }

    private func connect(_ id: String) async -> FakeLink {
        let before = links.count
        model.switchTo(Desktop(["id": id, "name": "Mac \(id)"])!)
        await until("a link to \(id)") { links.count > before }
        let link = links.last!
        link.listener.onStatus(status: .confirmed(permission: "control"))
        await until("confirmed") { model.confirmed }
        return link
    }

    /// Runs an action that opens a link of its own, and confirms that link.
    private func act(_ button: String, _ payload: NotificationPayload, permission: String = "control") async -> NotificationPayload.Result? {
        let before = links.count
        let running = Task { await model.performAction(button, payload, typed: nil) }
        await until("the link of the action") { links.count > before }
        links.last!.listener.onStatus(status: .confirmed(permission: permission))
        links.last!.listener.onState(stateJson: #"{"capabilities":["approvals"]}"#)
        return await running.value
    }

    func testAButtonAnswersOnTheComputerOfThePayloadOverItsOwnLink() async throws {
        let open = await connect("A")
        // A computer this phone connected to before.
        try model.secrets.savePin("B", key)
        let result = await act("ALLOW", payload("B"))
        XCTAssertEqual(result?.state, .allowed)
        let other = links.last!
        XCTAssertEqual(other.config.desktopId, "B")
        XCTAssertEqual(other.requests("session.answerApproval").count, 1)
        XCTAssertNotNil(other.requests("session.answerApproval").first?.commandId)
        XCTAssertTrue(other.isClosed)
        XCTAssertEqual(open.requests("session.answerApproval").count, 0)
        XCTAssertFalse(open.isClosed)
        XCTAssertEqual(model.currentDesktop?.id, "A")
    }

    func testTheOpenLinkIsUsedForItsOwnComputer() async {
        let link = await connect("A")
        let result = await model.performAction("DENY", payload("A"), typed: nil)
        XCTAssertEqual(result?.state, .denied)
        XCTAssertEqual(links.count, 1)
        XCTAssertEqual(link.requests("session.answerApproval").first?.params["decision"] as? String, "deny")
    }

    func testTwoActionsAtOnceBothArrive() async throws {
        try model.secrets.savePin("B", key)
        var running: [Task<NotificationPayload.Result?, Never>] = []
        for chat in ["s1", "s2"] {
            var request = payload("B")
            request.chat.id = chat
            let before = links.count
            running.append(Task { await model.performAction("DENY", request, typed: nil) })
            await until("the link of the action") { links.count > before }
            links.last!.hold("session.answerApproval")
            links.last!.listener.onStatus(status: .confirmed(permission: "control"))
            links.last!.listener.onState(stateJson: #"{"capabilities":["approvals"]}"#)
            await until("sent") { !links.last!.requests("session.answerApproval").isEmpty }
        }
        // A third waits for one of them: the computer keeps only a few sessions per phone.
        var third = payload("B")
        third.chat.id = "s3"
        model.actionTimeout = .milliseconds(200)
        let waited = await model.performAction("DENY", third, typed: nil)
        XCTAssertEqual(waited?.state, .notSent)
        XCTAssertEqual(links.count, 2)
        links.forEach { $0.release("session.answerApproval") }
        for task in running {
            let result = await task.value
            XCTAssertEqual(result?.state, .denied)
        }
    }

    func testASecondContinueIsNotAnsweredByTheReceiptOfTheFirst() async {
        let link = await connect("A")
        link.script("conversation.send", [.failure(LinkError.Desktop(message: CommandIds.notAnsweredYet, code: nil, retryAfter: nil))])
        var finished = NotificationPayload(kind: .finished, desktopId: "A", desktopName: "Mac A", chat: ChatRef(.session, id: "s1", title: "One"))
        finished.at = 1
        let first = await model.performAction("REPLY", finished, typed: "continue")
        finished.at = 2
        let second = await model.performAction("REPLY", finished, typed: "continue")
        XCTAssertEqual(first?.state, .unknown)
        XCTAssertEqual(second?.state, .replied)
        XCTAssertEqual(Set(link.requests("conversation.send").compactMap(\.commandId)).count, 2)
    }

    func testAButtonNeverPinsAComputerAndAReadOnlyPhoneSendsNothing() async throws {
        let none = await model.performAction("ALLOW", payload("B"), typed: nil)
        XCTAssertEqual(none?.state, .noAccess)
        XCTAssertEqual(links.count, 0)
        XCTAssertNil(try model.secrets.pin("B"))
        try model.secrets.savePin("B", key)
        let result = await act("ALLOW", payload("B"), permission: "view")
        XCTAssertEqual(result?.state, .readOnly)
        XCTAssertEqual(links.last!.requests("session.answerApproval").count, 0)
        XCTAssertTrue(links.last!.isClosed)
    }

    func testAComputerThatDoesNotAnswerIsNotSent() async throws {
        try model.secrets.savePin("B", key)
        model.actionTimeout = .milliseconds(200)
        let result = await model.performAction("DENY", payload("B"), typed: nil)
        XCTAssertEqual(result?.state, .notSent)
        XCTAssertEqual(links.last!.requests("session.answerApproval").count, 0)
        XCTAssertTrue(links.last!.isClosed)
    }

    func testClearingTheAccountRemovesNotificationsActivitiesAndSharedFlags() async {
        _ = await connect("A")
        model.shared.signedIn = true
        model.shared.setControl(true, "A")
        model.turnStarted(sessionId: "s1", title: "One", project: nil)
        XCTAssertEqual(activities.current.count, 1)

        let before = (shelf.removedAll, activities.endedAll)
        model.clearAccount()
        XCTAssertEqual(shelf.removedAll, before.0 + 1)
        XCTAssertEqual(activities.endedAll, before.1 + 1)
        XCTAssertTrue(activities.current.isEmpty)
        XCTAssertFalse(model.shared.signedIn)
        XCTAssertFalse(model.shared.canControl("A"))
        // Nothing starts again for an account that is gone.
        model.turnStarted(sessionId: "s1", title: "One", project: nil)
        XCTAssertTrue(activities.current.isEmpty)
    }

    func testAWidgetLinkGoesToTheComputerItNames() async {
        _ = await connect("A")
        await model.open(url: DeepLinks.session("s1", computer: "nobody"), from: "nobody")
        XCTAssertEqual(model.currentDesktop?.id, "A")
        XCTAssertNil(model.pendingRoute)

        model.handle(url: DeepLinks.session("s2", computer: "B"))
        for _ in 0..<200 where model.pendingRoute == nil { try? await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.currentDesktop?.id, "B")
        XCTAssertEqual(model.pendingRoute?.id, "s2")
    }

    func testTheWidgetSettingsSwitchLiveActivitiesOffAndKeepOneHideChoice() async {
        _ = await connect("A")
        let backend = LinkBackend(model: model)
        model.turnStarted(sessionId: "s1", title: "One", project: nil)
        XCTAssertEqual(activities.current.count, 1)

        backend.setLiveActivities(false)
        XCTAssertTrue(activities.current.isEmpty)
        XCTAssertEqual(backend.widgetSettings()?.liveActivity?.shown, false)
        model.turnStarted(sessionId: "s1", title: "One", project: nil)
        XCTAssertTrue(activities.current.isEmpty)
        backend.setLiveActivities(true)

        // Widgets, notifications and Live Activities read the same "Hide while locked".
        var options = backend.widgetSettings()!.options
        options.hideWhileLocked = false
        backend.setWidgetOptions(options)
        XCTAssertFalse(model.shared.hideWhileLocked)
        model.shared.hideWhileLocked = true
        XCTAssertEqual(backend.widgetSettings()?.options.hideWhileLocked, true)
    }

    func testAButtonReplacesTheRequestWithHowItWentAndTakesADoneOneAway() async {
        _ = await connect("A")
        model.resultLifetime = .milliseconds(20)
        await model.notifications.handle(action: "ALLOW", typed: nil, userInfo: payload("A").userInfo, identifier: "A:s1:ask")
        XCTAssertEqual(shelf.added.map(\.content.title), ["Allowed once"])
        XCTAssertEqual(shelf.added.first?.content.categoryIdentifier, "OPEN")
        XCTAssertEqual(shelf.removed, ["A:s1:ask", "A:s1:ask"])
    }

    func testAnAnswerThatArrivesAfterSigningOutPostsNothing() async {
        let link = await connect("A")
        link.hold("session.answerApproval")
        let tap = Task { await model.notifications.handle(action: "ALLOW", typed: nil, userInfo: payload("A").userInfo, identifier: "A:s1:ask") }
        await until("sent") { !link.requests("session.answerApproval").isEmpty }
        model.clearAccount()
        link.release("session.answerApproval")
        await tap.value
        XCTAssertTrue(shelf.added.isEmpty)
    }

    func testAnAnsweredRequestLeavesTheLockScreen() async {
        let link = await connect("A")
        link.answer("workspace.list", .success(#"{"sessions":[{"id":"s1","title":"One","busy":true,"waiting":"approval"}],"monos":[]}"#))
        await model.refreshWorkspace()
        link.answer("workspace.list", .success(#"{"sessions":[{"id":"s1","title":"One","busy":true}],"monos":[]}"#))
        await model.refreshWorkspace()
        XCTAssertTrue(shelf.removed.contains("A:s1:ask"))
    }

    private static let asking = #"{"sessions":[{"id":"s1","title":"One","busy":true,"waiting":"approval"}],"monos":[]}"#

    private func approvals(_ id: String) -> String { #"{"approvals":[{"requestId":"\#(id)","label":"Edit 1 file","detail":"a.ts","truncated":false,"risk":"low"}]}"# }

    func testTheNextRequestOfAChatIsAnnouncedAfterAnAnswerFromTheLockScreen() async {
        let link = await connect("A")
        model.resultLifetime = .milliseconds(20)
        link.answer("workspace.list", .success(Self.asking))
        await model.refreshWorkspace()
        await model.notifications.handle(action: "ALLOW", typed: nil, userInfo: payload("A").userInfo, identifier: "A:s1:ask")
        // Still the one just answered: nothing new.
        let before = shelf.added.count
        await model.refreshWorkspace()
        XCTAssertEqual(shelf.added.count, before)
        // Step 2, and the list looks exactly as before.
        link.answer("conversation.read", .success(approvals("r2")))
        await model.refreshWorkspace()
        XCTAssertEqual(shelf.added.count, before + 1)
        XCTAssertEqual(shelf.added.last?.identifier, "A:s1:ask")
        XCTAssertEqual(NotificationPayload.parse(shelf.added.last!.content.userInfo)?.requestId, "r2")
        // Answered at the computer and replaced at once: announced too.
        link.answer("conversation.read", .success(approvals("r3")))
        await model.refreshWorkspace()
        XCTAssertEqual(NotificationPayload.parse(shelf.added.last!.content.userInfo)?.requestId, "r3")
        await model.refreshWorkspace()
        XCTAssertEqual(shelf.added.count, before + 2)
    }

    func testAResultNeitherReplacesNorRemovesANewerRequest() async {
        let link = await connect("A")
        model.resultLifetime = .milliseconds(20)
        link.hold("session.answerApproval")
        let tap = Task { await model.notifications.handle(action: "ALLOW", typed: nil, userInfo: payload("A").userInfo, identifier: "A:s1:ask") }
        await until("sent") { !link.requests("session.answerApproval").isEmpty }
        var next = payload("A")
        next.requestId = "r2"
        await model.notifications.add(next, canControl: true, identifier: "A:s1:ask")
        link.release("session.answerApproval")
        await tap.value
        XCTAssertEqual(shelf.added.map(\.identifier), ["A:s1:ask", "A:s1:ask:result"])
        XCTAssertFalse(shelf.removed.contains("A:s1:ask"))

        // The other order: the request arrives while the result stands.
        model.resultLifetime = .milliseconds(300)
        link.answer("conversation.read", .success(approvals("r2")))
        let later = Task { await model.notifications.handle(action: "DENY", typed: nil, userInfo: next.userInfo, identifier: "A:s1:ask") }
        await until("the result") { shelf.added.count == 3 }
        next.requestId = "r3"
        await model.notifications.add(next, canControl: true, identifier: "A:s1:ask")
        let removed = shelf.removed.count
        await later.value
        XCTAssertEqual(shelf.removed.count, removed)
        XCTAssertEqual(shelf.added[2].content.title, "Denied")
    }

    func testARequestLeftOverFromBeforeTheStartIsTakenAway() async {
        shelf.onScreen = [("A:s9:ask", "r9"), ("A:s1:ask", "r0"), ("B:s9:ask", "r9")]
        let link = await connect("A")
        link.answer("workspace.list", .success(Self.asking))
        await model.refreshWorkspace()
        XCTAssertTrue(shelf.removed.contains("A:s9:ask"))
        XCTAssertFalse(shelf.removed.contains("A:s1:ask"))
        XCTAssertFalse(shelf.removed.contains("B:s9:ask"))
        // The one of s1 that is shown is not the one that waits.
        XCTAssertEqual(shelf.added.last.flatMap { NotificationPayload.parse($0.content.userInfo)?.requestId }, "r1")
    }

    private func mirrored() -> (StuckTickets, WidgetStore) {
        let tickets = StuckTickets()
        let folder = SharedFolder(url: FileManager.default.temporaryDirectory.appendingPathComponent("lost-\(UUID().uuidString)", isDirectory: true))
        model.mirror = ExtensionMirror(tickets: tickets, folder: folder)
        model.mirror.redraw = {}
        addTeardownBlock { folder.wipe() }
        return (tickets, WidgetStore(folder: folder))
    }

    /// A connected computer with its names in the widgets, an activity and a request on the lock screen.
    private func shownEverywhere() async throws -> (FakeLink, StuckTickets, WidgetStore) {
        let (tickets, widgets) = mirrored()
        try model.secrets.savePin("B", key)
        let link = await connect("A")
        await model.loadDesktops()
        link.answer("workspace.list", .success(Self.asking))
        await model.refreshWorkspace()
        model.turnStarted(sessionId: "s1", title: "One", project: nil)
        shelf.onScreen = [("A:s1:ask", "r1"), ("B:s1:ask", "r1")]
        XCTAssertEqual(tickets.held?.computers.map(\.id).sorted(), ["A", "B"])
        XCTAssertEqual(widgets.state()?.computers.map(\.id), ["A"])
        return (link, tickets, widgets)
    }

    private func expectGone(_ tickets: StuckTickets, _ widgets: WidgetStore) async {
        XCTAssertEqual(tickets.held?.computers.map(\.id), ["B"])
        XCTAssertEqual(widgets.state()?.paired.map(\.id), ["B"])
        XCTAssertEqual(widgets.state()?.computers, [])
        XCTAssertTrue(activities.current.isEmpty)
        XCTAssertFalse(model.shared.canControl("A"))
        await until("its notifications removed") { shelf.removed.contains("A:s1:ask") }
        XCTAssertFalse(shelf.removed.contains("B:s1:ask"))
        // The account still lists it and the pin stays: a later read must not bring it back.
        await model.loadDesktops()
        XCTAssertEqual(tickets.held?.computers.map(\.id), ["B"])
        XCTAssertEqual(widgets.state()?.paired.map(\.id), ["B"])
    }

    func testARevokedPhoneShowsNothingOfThatComputerUntilItIsConfirmedAgain() async throws {
        let (link, tickets, widgets) = try await shownEverywhere()
        link.listener.onStatus(status: .stopped(reason: "revoked", message: ""))
        await until("noticed") { model.prefs.lostAccess == ["A"] }
        await expectGone(tickets, widgets)
        link.listener.onStatus(status: .confirmed(permission: "control"))
        await until("back") { tickets.held?.computers.count == 2 }
        XCTAssertEqual(widgets.state()?.paired.map(\.id).sorted(), ["A", "B"])
    }

    func testAForgottenComputerLeavesTheWidgetsAndTheShareSheet() async throws {
        let (_, tickets, widgets) = try await shownEverywhere()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        try await backend.forgetComputer()
        await expectGone(tickets, widgets)
    }

    func testATicketThatCouldNotBeRemovedIsRemovedLater() {
        let (tickets, _) = mirrored()
        tickets.held = ShareTicket(server: server, userId: "u1", deviceId: "d", cookie: "fake", privateKey: key, computers: [], lastDesktopId: nil)
        tickets.stuck = 1
        model.clearAccount()
        XCTAssertNotNil(tickets.held)
        model.foreground()
        XCTAssertNil(tickets.held)
    }

    func testLeavingAComputerEndsItsActivities() async {
        _ = await connect("A")
        model.turnStarted(sessionId: "s1", title: "One", project: nil)
        XCTAssertEqual(activities.current.count, 1)
        model.switchTo(Desktop(["id": "B", "name": "Mac B"])!)
        XCTAssertTrue(activities.current.isEmpty)
    }

    func testATapGoesToThePlaceOfItsKindAndAGoneRequestToTheInbox() async {
        let link = await connect("A")
        link.answer("workspace.list", .success(#"{"sessions":[{"id":"s1","title":"One","busy":true,"waiting":"approval"}],"monos":[]}"#))
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        await model.refreshWorkspace()
        await until("the list") { backend.store.loaded }
        await model.openNotification(payload("A"))
        await until("the request") { backend.store.path.count == 2 }
        XCTAssertEqual(backend.store.path.last, .approvals(.request(ChatRef(.session, id: "s1", title: "One"), id: "r1")))
        var gone = payload("A")
        gone = NotificationPayload(kind: .approval, desktopId: "A", desktopName: "Mac A", chat: ChatRef(.session, id: "s9", title: "Nine"))
        gone.requestId = "r9"
        await model.openNotification(gone)
        await until("the Inbox") { backend.store.answeredNotice != nil }
        XCTAssertEqual(backend.store.tab, .inbox)
        XCTAssertTrue(backend.store.path.isEmpty)
        await model.openNotification(nil)
        await until("the settings") { backend.store.path == [.preferences(.notifications)] }
    }

    func testATapOfAnotherAccountsComputerOpensNothing() async {
        await model.open(pending: .notification(payload("Z")))
        XCTAssertNil(model.pendingOpen)
        XCTAssertNil(model.currentDesktop)
        XCTAssertNotNil(model.error)
    }

    func testALiveActivityFollowsTheListAndEndsAfterAWhile() {
        let session = { (busy: Bool, waiting: String?) in SessionCard(["id": "s1", "title": "One", "busy": busy, "waiting": waiting as Any])! }
        model.activities.start(TurnActivity(desktopId: "A", desktopName: "Mac A", target: "session", chatId: "s1", title: "One", project: nil))
        model.activities.follow(desktopId: "A", sessions: [session(true, "question")], questions: ["s1": "Which?"])
        XCTAssertEqual(activities.current.first?.state.phase, .waiting)
        XCTAssertEqual(activities.current.first?.state.line, "Which?")
        model.activities.follow(desktopId: "A", sessions: [session(false, nil)], questions: [:])
        XCTAssertTrue(activities.current.isEmpty)
        XCTAssertNotNil(activities.ended["a1"] ?? nil)
    }
}
