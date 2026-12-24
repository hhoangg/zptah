import XCTest
@testable import Zptah
@testable import ZptahShared
@testable import ZptahUI

/// The findings of the final review of money, data and secrets, on the real app's code path.
@MainActor
final class FinalReviewAppTests: XCTestCase {
    private var model: AppModel!
    private var links: [FakeLink] = []
    private let server = "https://zptah.test"
    private let key = Data(repeating: 7, count: 32)

    override func setUp() async throws {
        FakeServer.reset()
        WorkerAPI.testProtocols = [FakeServer.self]
        for name in ["deviceId", "owner", "lastDesktopId", "lastHandle", "keepAlive", "cookieRemovalFailed"] { UserDefaults.standard.removeObject(forKey: name) }
        UserDefaults.standard.set(server, forKey: "baseURL")
        for account in try Keychain().accounts() { try Keychain().remove(account) }
        SessionCookie.store("cookie-1", from: server)
        FakeServer.on("GET /api/me", 200, ["user": ["id": "u1", "handle": "u1"], "recoveryAckAt": 1, "recoveryCodesLeft": 10, "recoveryOnly": false])
        FakeServer.on("POST /api/devices", 200, ["deviceId": "device-1"])
        FakeServer.on("GET /api/desktops/A", 200, ["publicKey": Base64URL.encode(key), "fingerprint": keyFingerprint(publicKey: key)])
        FakeServer.on("POST /api/desktops/A/grants", 200, ["grant": ["state": "confirmed"]])
        FakeServer.on("POST /api/auth/logout")
        links = []
        model = AppModel()
        model.makeLink = { [unowned self] config, listener in
            let link = FakeLink(config, listener)
            self.links.append(link)
            return link
        }
    }

    override func tearDown() async throws {
        model.disconnect()
        model = nil
        SessionCookie.secrets = Keychain()
        UserDefaults.standard.removeObject(forKey: "cookieRemovalFailed")
        WorkerAPI.testProtocols = []
    }

    private func connect() async -> FakeLink {
        model.switchTo(Desktop(["id": "A", "name": "Mac A"])!)
        await until("a link") { !self.links.isEmpty }
        let link = links.last!
        link.listener.onStatus(status: .confirmed(permission: "control"))
        await until("confirmed") { self.model.confirmed }
        return link
    }

    private let lost = LinkError.Desktop(message: CommandIds.notAnsweredYet, code: "", retryAfter: nil)
    private let stillWorking = LinkError.Desktop(message: "Desktop is still working on this; try again", code: "", retryAfter: nil)

    // MARK: F1

    func testTryAgainAfterALostSendAndWakeSendsTheSameCommand() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let chat = ChatStore(ChatRef(.session, id: "s1", title: "One"))
        link.script("conversation.send", [.failure(lost), .success(#"{"wake":true,"queued":true}"#)])
        await chat.deliver("Ship it", [], wake: true, with: backend, computer: "Mac A")
        await chat.retry(with: backend, computer: "Mac A")
        let sends = link.requests("conversation.send")
        XCTAssertEqual(sends.count, 2)
        XCTAssertNotNil(sends[0].commandId)
        XCTAssertEqual(sends[0].commandId, sends[1].commandId)
        XCTAssertEqual(sends[1].params["wake"] as? Bool, true)
        XCTAssertEqual(JSON.text(sends[0].params), JSON.text(sends[1].params))
    }

    // MARK: F5

    func testARepeatedMoveAfterALostAnswerIsNotCalledAsked() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        for (move, method) in [({ try await backend.moveToCloud(session: "s1", kind: "sandbox") }, "cloud.moveToCloud"),
                               ({ try await backend.moveToLocal(session: "s2") }, "cloud.moveToLocal")] {
            link.script(method, [.failure(lost)])
            do { try await move(); XCTFail("lost") } catch {}
            do {
                try await move()
                XCTFail("said to be asked")
            } catch {
                XCTAssertEqual(error.localizedDescription, "Could not confirm the move. Check it on the computer.")
            }
            // Its answer arrived, so the next one is a new move.
            try await move()
            let ids = link.requests(method).map(\.commandId)
            XCTAssertEqual(ids[0], ids[1])
            XCTAssertNotEqual(ids[1], ids[2])
        }
    }

    func testARefusedMoveIsAskedWhenItIsTakenLater() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.script("cloud.moveToCloud", [.failure(LinkError.Desktop(message: "A turn is running", code: "session_busy", retryAfter: nil))])
        do { try await backend.moveToCloud(session: "s1", kind: "sandbox"); XCTFail("refused") } catch {}
        try await backend.moveToCloud(session: "s1", kind: "sandbox")
    }

    // MARK: M6

    func testStillWorkingOnThisMayHaveBeenDone() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.answer("conversation.send", .failure(stillWorking))
        let chat = ChatStore(ChatRef(.session, id: "s1", title: "One"))
        backend.open(chat)
        chat.draft = "Ship it"
        await chat.send(with: backend, computer: "Mac A")
        XCTAssertEqual(link.requests("conversation.send").count, 1)
        XCTAssertEqual(chat.unsent?.problems.map(\.cause), [.unconfirmed])
    }

    // MARK: M2

    func testAKeptReplyReachesTheChatsBox() async throws {
        _ = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        var payload = NotificationPayload(kind: .finished, desktopId: "A", desktopName: "Mac A", chat: ChatRef(.session, id: "s1", title: "One"))
        payload.result = .init(state: .stopped, text: "And the changelog")
        await model.openNotification(payload)
        await until("the draft") { !backend.store.drafts.isEmpty }
        XCTAssertEqual(backend.store.takeDraft(for: ChatRef(.session, id: "s1", title: "Another title")), "And the changelog")
    }

    // MARK: M4

    private final class StuckPins: SecretStore {
        let real = Keychain()
        func read(_ account: String) throws -> Data? { try real.read(account) }
        func write(_ data: Data, for account: String) throws { try real.write(data, for: account) }
        func remove(_ account: String) throws {
            if account.hasPrefix(KeychainKey.pinPrefix) { throw SecretError(status: -25308) }
            try real.remove(account)
        }
        func accounts() throws -> [String] { try real.accounts() }
    }

    func testAForgetThatFailsHalfwayLeavesNoTicketWithTheOldKey() async throws {
        let tickets = MemoryTickets()
        model.mirror = ExtensionMirror(tickets: tickets, folder: nil)
        model.mirror.write(ShareTicket(server: server, userId: "u1", deviceId: "device-1", cookie: "cookie-1", privateKey: key, computers: [.init(id: "A", name: "Mac A", publicKey: key)], lastDesktopId: nil))
        XCTAssertNotNil(try tickets.read())
        try Keychain().write(key, for: KeychainKey.desktopPin("A"))
        model.secrets = PhoneSecrets(store: StuckPins())
        await model.forgetPhone()
        XCTAssertNotNil(model.error)
        XCTAssertNil(try tickets.read())
    }

    // MARK: M5

    private final class StuckCookie: SecretStore {
        var stuck = true
        let real = Keychain()
        func read(_ account: String) throws -> Data? { try real.read(account) }
        func write(_ data: Data, for account: String) throws { try real.write(data, for: account) }
        func remove(_ account: String) throws {
            if stuck { throw SecretError(status: -25308) }
            try real.remove(account)
        }
        func accounts() throws -> [String] { try real.accounts() }
    }

    func testACookieThatCannotBeRemovedDoesNotSignInAgain() throws {
        let store = StuckCookie()
        SessionCookie.secrets = store
        SessionCookie.clear(for: server)
        XCTAssertNil(SessionCookie.value(for: server))
        XCTAssertNotNil(try Keychain().read(KeychainKey.sessionCookie), "still there")
        store.stuck = false
        XCTAssertNil(SessionCookie.value(for: server))
        XCTAssertNil(try Keychain().read(KeychainKey.sessionCookie), "tried again")
        SessionCookie.store("cookie-2", from: server)
        XCTAssertEqual(SessionCookie.value(for: server), "cookie-2")
    }
}
