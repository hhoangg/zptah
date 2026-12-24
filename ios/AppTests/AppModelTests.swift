import XCTest
import ZptahShared
import ZptahUI
@testable import Zptah

@MainActor
final class AppModelTests: XCTestCase {
    private var model: AppModel!
    private var links: [FakeLink] = []
    private let server = "https://zptah.test"
    private let key = Data(repeating: 7, count: 32)

    override func setUp() async throws {
        FakeServer.reset()
        WorkerAPI.testProtocols = [FakeServer.self]
        for name in ["deviceId", "owner", "lastDesktopId", "lastHandle", "keepAlive"] { UserDefaults.standard.removeObject(forKey: name) }
        UserDefaults.standard.set(server, forKey: "baseURL")
        for account in try Keychain().accounts() { try Keychain().remove(account) }
        SessionCookie.store("cookie-1", from: server)
        account("u1", device: "device-1")
        for id in ["A", "B"] {
            FakeServer.on("GET /api/desktops/\(id)", 200, ["publicKey": Base64URL.encode(key), "fingerprint": keyFingerprint(publicKey: key)])
            FakeServer.on("POST /api/desktops/\(id)/grants", 200, ["grant": ["state": "confirmed"]])
        }
        FakeServer.on("GET /api/desktops", 200, ["desktops": [["id": "A", "name": "Mac A"], ["id": "B", "name": "Mac B"]]])
        FakeServer.on("POST /api/auth/logout")
        links = []
        model = newModel()
    }

    override func tearDown() async throws {
        model.disconnect()
        model = nil
        WorkerAPI.testProtocols = []
    }

    private func newModel() -> AppModel {
        let model = AppModel()
        model.makeLink = { [unowned self] config, listener in
            let link = FakeLink(config, listener)
            self.links.append(link)
            return link
        }
        return model
    }

    private func account(_ user: String, device: String) {
        FakeServer.on("GET /api/me", 200, ["user": ["id": user, "handle": user], "recoveryAckAt": 1, "recoveryCodesLeft": 10, "recoveryOnly": false])
        FakeServer.on("POST /api/devices", 200, ["deviceId": device])
    }

    func testOnlyALinkOfThisAppThatLeadsNowhereShowsTheErrorPage() {
        model.handle(url: URL(string: "https://zptah.test/somewhere")!)
        XCTAssertFalse(model.unknownLink)
        model.handle(url: URL(string: "zptah://session/abc")!)
        XCTAssertFalse(model.unknownLink)
        model.handle(url: URL(string: "zptah://nowhere")!)
        XCTAssertTrue(model.unknownLink)
        model.clearAccount()
        XCTAssertFalse(model.unknownLink)
    }

    private func desktop(_ id: String) -> Desktop { Desktop(["id": id, "name": "Mac \(id)"])! }

    /// Opens a computer and has it confirm this phone.
    @discardableResult
    private func connect(_ id: String) async -> FakeLink {
        let before = links.count
        model.switchTo(desktop(id))
        await until("a link to \(id)") { links.count > before }
        let link = links.last!
        link.listener.onStatus(status: .confirmed(permission: "control"))
        await until("confirmed") { model.confirmed }
        return link
    }

    private func reason() -> String? { if case .stopped(let reason, _) = model.linkStatus { reason } else { nil } }

    // MARK: Leaving a computer (I1, I12)

    func testTheBackendOfAComputerThatWasLeftIsFreedAndTakesNoRoutes() async {
        let shown = ShownComputer()
        await connect("A")
        shown.follow("A", model)
        weak var old = shown.backend
        weak var oldStore = shown.backend?.store
        old?.open(ChatStore(ChatRef(.session, id: "s1", title: "One")))
        let vault = shown.backend!.store.vault
        vault.show(VaultSecret("not a real value"), of: "v1")
        await connect("B")
        // Between the switch and the new screen: the old backend must leave the route alone.
        model.pendingRoute = ChatTarget(kind: "session", id: "s2", title: "Two")
        for _ in 0..<20 { await Task.yield(); try? await Task.sleep(nanoseconds: 1_000_000) }
        XCTAssertNotNil(model.pendingRoute)
        shown.follow("B", model)
        XCTAssertEqual(shown.backend?.store.path, [.chat(ChatRef(.session, id: "s2", title: "Two"))])
        await until("the old backend is freed") { old == nil && oldStore == nil }
        XCTAssertNil(vault.revealed)
        shown.follow(nil, model)
        XCTAssertNil(shown.backend)
    }

    func testAClosedChatStopsItsWatchAndLeavesTheOtherOneOfTheSameSession() async {
        let link = await connect("A")
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let ref = ChatRef(.session, id: "s1", title: "One")
        let below = ChatStore(ref), above = ChatStore(ref)
        backend.open(below)
        backend.open(above)
        await until("two watches") { link.rids.count == 2 }
        await until("both registered") { backend.chats.count == 2 }
        for _ in 0..<20 { await Task.yield() }
        backend.close(above)
        await until("one stops") { link.stopped.count == 1 }
        XCTAssertEqual(backend.chats.count, 1)
        XCTAssertEqual(model.visibleChat?.id, "s1", "the chat below is on screen again")
        backend.close(below)
        await until("the other too") { Set(link.stopped) == Set(link.rids) }
        XCTAssertNil(model.visibleChat)
    }

    // MARK: The transcript after a reconnect (I9)

    func testAReopenedChatStartsAtTheFirstTurnHeld() async {
        let link = await connect("A")
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let chat = ChatStore(ChatRef(.session, id: "s1", title: "One"))
        backend.open(chat)
        await until("a watch") { link.rids.count == 1 }
        XCTAssertNil(link.watches[0]["from"])
        XCTAssertEqual(link.watches[0]["incremental"] as? Bool, true)
        let turns = { (range: ClosedRange<Int>) in range.map { ["id": "t\($0)", "items": [["type": "user", "id": "i\($0)", "text": "m\($0)"]]] as [String: Any] } }
        link.listener.onWatchFrame(rid: link.rids[0], frameJson: JSON.text(["order": ["t3", "t4"], "turns": turns(3...4), "older": true, "busy": false]))
        await until("turns") { backend.chats[chat.id]?.link.turns.count == 2 }
        link.answer("conversation.older", .success(JSON.text(["turns": turns(1...2), "older": false])))
        await backend.loadOlder(chat)
        XCTAssertEqual(backend.chats[chat.id]?.link.earlier.turns.count, 2)
        link.listener.onWatchClosed(rid: link.rids[0], error: nil)
        link.listener.onStatus(status: .confirmed(permission: "control"))
        await until("a second watch") { link.watches.count == 2 }
        XCTAssertEqual(link.watches[1]["from"] as? String, "t1")
    }

    // MARK: Command ids (I10)

    func testARetryOfALostCommandCarriesItsId() async throws {
        let link = await connect("A")
        let params: [String: Any] = ["conversationId": "s1", "text": "hi"]
        link.answer("conversation.send", .failure(LinkError.SessionEnded))
        for _ in 0..<2 { _ = try? await model.request("conversation.send", params) }
        link.answer("conversation.send", .success("{}"))
        _ = try await model.request("conversation.send", params)
        _ = try await model.request("conversation.send", params)
        let ids = link.requests("conversation.send").map(\.commandId)
        XCTAssertNotNil(ids[0])
        XCTAssertEqual(ids[0], ids[1])
        XCTAssertEqual(ids[1], ids[2])
        XCTAssertNotEqual(ids[2], ids[3], "the same words sent later are a new message")
        _ = try await model.request("conversation.read", ["conversationId": "s1"])
        XCTAssertEqual(link.requests("conversation.read").map(\.commandId), [nil], "a read is never answered from a receipt")
    }

    func testALostAnswerIsNotCalledNotSent() async {
        let link = await connect("A")
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let chat = ChatStore(ChatRef(.session, id: "s1", title: "One"))
        for error in [LinkError.SessionEnded, .Desktop(message: "late", code: "timeout", retryAfter: nil)] {
            link.answer("conversation.send", .failure(error))
            do { try await backend.send(OutgoingMessage(text: "hi"), to: chat); XCTFail("sent") } catch {
                XCTAssertEqual((error as? SendRefused)?.code, "timeout")
            }
        }
    }

    // MARK: The account (I5)

    func testTheExtensionsGetASignInOnlyWhileSignedInAndOnlyPinnedComputers() async throws {
        let tickets = MemoryTickets()
        let folder = SharedFolder(url: FileManager.default.temporaryDirectory.appendingPathComponent("mirror-\(UUID().uuidString)"))
        model.mirror = ExtensionMirror(tickets: tickets, folder: folder)
        await model.loadDesktops()
        await connect("A")
        model.shareWithExtensions()
        let ticket = try XCTUnwrap(tickets.ticket)
        XCTAssertEqual(ticket.userId, "u1")
        XCTAssertEqual(ticket.cookie, "cookie-1")
        XCTAssertEqual(ticket.computers.map(\.id), ["A"], "B was never opened, so its key is not pinned")
        try folder.write(["x": "y"], to: "widgets.json")
        await model.signOut()
        XCTAssertNil(tickets.ticket)
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.url.path))
        // A late call finds nothing to hand over.
        model.shareWithExtensions()
        XCTAssertNil(tickets.ticket)
    }

    func testAnEndedSessionAlsoTakesTheSignInFromTheExtensions() async throws {
        let tickets = MemoryTickets()
        model.mirror = ExtensionMirror(tickets: tickets, folder: nil)
        await model.loadDesktops()
        await connect("A")
        model.shareWithExtensions()
        XCTAssertNotNil(tickets.ticket)
        model.sessionLost()
        XCTAssertNil(tickets.ticket)
    }

    func testWidgetsGetNamesAndCountsButNoMessageTextAndSigningOutTakesThem() async throws {
        let folder = SharedFolder(url: FileManager.default.temporaryDirectory.appendingPathComponent("widgets-\(UUID().uuidString)"))
        model.mirror = ExtensionMirror(tickets: MemoryTickets(), folder: folder)
        var redraws = 0
        model.mirror.redraw = { redraws += 1 }
        let json = ##"{"projects":[{"id":"p","name":"storefront"}],"monos":[{"id":"m","name":"Pixel","status":"needs-you","lastMessage":"secret words","mascot":"ghost","color":"#F4BF25"}],"sessions":[{"id":"s","title":"Fix login","projectId":"p","busy":true},{"id":"t","title":"Pay","projectId":"p","waiting":"approval","preview":"approval words","lastMessage":"secret words"}]}"##
        let reading = WidgetReading.computer(id: "A", name: "Mac", online: true, savedAt: Date(), json: json)
        XCTAssertEqual(reading.running, 1)
        XCTAssertEqual(reading.waiting, 2)
        XCTAssertEqual(reading.monos.first?.color, 0xF4BF25)
        await model.loadDesktops()
        await connect("A")
        model.mirror.publish(paired: [WidgetPaired(id: "A", name: "Mac")], reading: reading, offline: nil)
        let written = try String(contentsOf: folder.url.appendingPathComponent(WidgetStore.stateFile), encoding: .utf8)
        XCTAssertTrue(written.contains("Fix login"))
        XCTAssertFalse(written.contains("secret words"))
        XCTAssertFalse(written.contains("approval words"))
        // The same reading a moment later is not written again.
        let before = redraws
        var again = reading
        again.savedAt = reading.savedAt.addingTimeInterval(20)
        model.mirror.publish(paired: [WidgetPaired(id: "A", name: "Mac")], reading: again, offline: nil)
        XCTAssertEqual(redraws, before)
        await model.signOut()
        XCTAssertNil(WidgetStore(folder: folder).state())
        XCTAssertGreaterThan(redraws, before)
        model.publishWidgets()
        XCTAssertNil(WidgetStore(folder: folder).state(), "a late call wrote for a signed-out phone")
    }

    func testAWidgetLinkOnlyOpensAPage() async {
        model.handle(url: URL(string: "zptah://inbox")!)
        XCTAssertEqual(model.pendingScreen, .inbox)
        model.pendingScreen = nil
        model.handle(url: URL(string: "zptah://inbox/allow")!)
        XCTAssertNil(model.pendingScreen)
        XCTAssertTrue(links.flatMap { $0.requests("session.answerApproval") }.isEmpty)
    }

    func testSigningOutLeavesNothingOfTheAccountAndTheNextOneIsItsOwnDevice() async throws {
        await model.loadDesktops()
        let link = await connect("A")
        XCTAssertEqual(model.prefs.owner, "u1")
        XCTAssertEqual(model.prefs.deviceId, "device-1")
        var cleared = 0
        model.accountData.onClear("test") { cleared += 1 }
        LocalMarks().setUnread(true, ChatRef(.mono, id: "m1", title: ""))
        await model.signOut()
        XCTAssertTrue(link.isClosed)
        XCTAssertEqual(cleared, 1)
        XCTAssertFalse(LocalMarks().isUnread(ChatRef(.mono, id: "m1", title: "")))
        XCTAssertNil(model.currentDesktop)
        XCTAssertTrue(model.desktops.isEmpty)
        XCTAssertNil(model.prefs.deviceId)
        XCTAssertNil(model.prefs.owner)
        XCTAssertNil(model.prefs.lastDesktopId)
        XCTAssertNil(model.prefs.lastHandle)
        XCTAssertFalse(model.signedIn)
        XCTAssertEqual(FakeServer.calls("POST /api/auth/logout").first?.body["deviceId"] as? String, "device-1")
        XCTAssertEqual(try model.secrets.pin("A"), key, "signing out is no way around the changed-key check")

        SessionCookie.store("cookie-2", from: server)
        account("u2", device: "device-2")
        model.signedIn = true
        await connect("B")
        XCTAssertEqual(model.prefs.deviceId, "device-2")
        XCTAssertEqual(links.last?.config.deviceId, "device-2")
    }

    func testAnEndedSessionClearsTheSameThings() async {
        let link = await connect("A")
        var cleared = 0
        model.accountData.onClear("test") { cleared += 1 }
        link.listener.onStatus(status: .needsLogin)
        await until("signed out") { !model.signedIn }
        XCTAssertTrue(model.signedOut)
        XCTAssertEqual(cleared, 1)
        XCTAssertNil(model.prefs.deviceId)
        XCTAssertNil(model.currentDesktop)
    }

    func testADeviceIdOfNobodyKnownIsNotUsed() async {
        model.prefs.deviceId = "someone-elses"
        await connect("A")
        XCTAssertEqual(links.last?.config.deviceId, "device-1")
        XCTAssertEqual(model.prefs.owner, "u1")
    }

    func testAnAnswerFromBeforeSigningOutIsDropped() async {
        FakeServer.hold("GET /api/desktops")
        let load = Task { await model.loadDesktops() }
        await until("asked") { !FakeServer.calls("GET /api/desktops").isEmpty }
        await model.signOut()
        FakeServer.release("GET /api/desktops")
        await load.value
        XCTAssertTrue(model.desktops.isEmpty)
        XCTAssertNil(model.prefs.owner)
    }

    func testALateSignOutDoesNotEndTheNextSession() async {
        FakeServer.hold("POST /api/auth/logout")
        FakeServer.on("POST /api/auth/logout", 401)
        let out = Task { await model.signOut() }
        await until("asked") { !FakeServer.calls("POST /api/auth/logout").isEmpty }
        XCTAssertFalse(model.signedIn, "at once")
        SessionCookie.store("cookie-2", from: server)
        FakeServer.release("POST /api/auth/logout")
        await out.value
        XCTAssertEqual(SessionCookie.value(for: server), "cookie-2")
        XCTAssertEqual(FakeServer.calls("POST /api/auth/logout").first?.cookie, "\(WorkerAPI.cookieName)=cookie-1")
    }

    // MARK: Access (I6)

    func testARevokedPhoneAsksAgainAsANewDeviceAndKeepsItsPins() async throws {
        // The pin of A is written again on the way; the one of B shows whether any was dropped.
        await connect("B")
        await connect("A")
        let old = try XCTUnwrap(model.secrets.store.read(KeychainKey.devicePrivateKey))
        FakeServer.refuse("POST /api/desktops/A/grants", 409, "conflict")
        model.switchTo(desktop("A"))
        await until("revoked") { reason() == "revoked" }

        FakeServer.on("POST /api/desktops/A/grants", 200, ["grant": ["state": "pending"]])
        FakeServer.on("DELETE /api/devices/device-1")
        account("u1", device: "device-9")
        let before = links.count
        await model.askAgain(desktop("A"))
        await until("asked again") { links.count > before }
        XCTAssertEqual(links.last?.config.deviceId, "device-9")
        XCTAssertNotEqual(try model.secrets.store.read(KeychainKey.devicePrivateKey), old)
        XCTAssertEqual(try model.secrets.pin("A"), key)
        XCTAssertEqual(try model.secrets.pin("B"), key)
        XCTAssertEqual(FakeServer.calls("DELETE /api/devices/device-1").count, 1)
    }

    func testAForgottenPhoneIsToldApartFromAComputerThatIsGone() async {
        FakeServer.refuse("POST /api/desktops/A/grants", 404, "not_found")
        model.switchTo(desktop("A"))
        await until("forgotten") { reason() == "phone_unknown" }
        FakeServer.refuse("GET /api/desktops/A", 404, "not_found")
        model.switchTo(desktop("A"))
        await until("gone") { reason() == "404" }
        XCTAssertTrue(links.isEmpty)
    }

    func testLeavingWhileAskingAgainStaysLeft() async {
        await connect("A")
        FakeServer.hold("DELETE /api/devices/device-1")
        FakeServer.on("DELETE /api/devices/device-1")
        let ask = Task { await model.askAgain(desktop("A")) }
        await until("forgetting") { !FakeServer.calls("DELETE /api/devices/device-1").isEmpty }
        model.switchTo(nil)
        FakeServer.release("DELETE /api/devices/device-1")
        await ask.value
        XCTAssertNil(model.currentDesktop)
        XCTAssertEqual(links.count, 1)
    }

    // MARK: Notifications and the start (minor 6 and 14)

    func testANotificationOpensItsOwnComputerFirst() async {
        await connect("B")
        var payload = NotificationPayload(kind: .finished, desktopId: "A", desktopName: "Mac A", chat: ChatRef(.session, id: "s1", title: "One"))
        payload.at = 1
        await model.openNotification(payload)
        XCTAssertEqual(model.currentDesktop?.id, "A")
        XCTAssertEqual(model.pendingOpen, .notification(payload))
    }

    func testTheLastComputerOpensOnceAfterTheStart() async {
        await connect("B")
        model.disconnect()
        model = newModel()
        await model.loadDesktops()
        XCTAssertEqual(model.currentDesktop?.id, "B")
        model.switchTo(nil)
        await model.loadDesktops()
        XCTAssertNil(model.currentDesktop, "leaving it is not undone")
    }

    // MARK: Settings (I7)

    func testTheAlertChoicesAreKeptAndAPauseKeepsTheKinds() async {
        await connect("A")
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        var settings = await backend.alertSettings()
        settings.paused = true
        settings.on = false
        settings.groups[0].finished = false
        _ = await backend.setAlerts(settings)
        XCTAssertTrue(model.prefs.alertsPaused)
        XCTAssertFalse(model.prefs.alertsOn)
        XCTAssertFalse(model.prefs.notifyFinished)
        XCTAssertTrue(model.prefs.notifyAsks)
        XCTAssertFalse(backend.canUsePasskeyForAccount, "no control that needs a passkey")
        XCTAssertFalse(backend.canDeleteAccount, "the server cannot do it")
        model.prefs.alertsPaused = false
        model.prefs.alertsOn = true
        model.prefs.notifyFinished = true
    }
}
