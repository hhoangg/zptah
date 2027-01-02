import SwiftUI
import XCTest
@testable import Zptah
@testable import ZptahUI

/// The findings of the review of the vault and Git, on the real app's code path: `AppModel` and `LinkBackend` over a
/// link the test controls.
@MainActor
final class ReviewFixAppTests: XCTestCase {
    private var model: AppModel!
    private var links: [FakeLink] = []
    private let server = "https://zptah.test"
    private let key = Data(repeating: 7, count: 32)
    private let project = ProjectRef(projectId: "p1", name: "shop")
    private let entry = VaultEntry(id: "v1", name: "Staging", origin: "https://shop.example", username: "u", note: "n")

    override func setUp() async throws {
        FakeServer.reset()
        WorkerAPI.testProtocols = [FakeServer.self]
        for name in ["deviceId", "owner", "lastDesktopId", "lastHandle", "keepAlive"] { UserDefaults.standard.removeObject(forKey: name) }
        UserDefaults.standard.set(server, forKey: "baseURL")
        for account in try Keychain().accounts() { try Keychain().remove(account) }
        SessionCookie.store("cookie-1", from: server)
        FakeServer.on("GET /api/me", 200, ["user": ["id": "u1", "handle": "u1"], "recoveryAckAt": 1, "recoveryCodesLeft": 10, "recoveryOnly": false])
        FakeServer.on("POST /api/devices", 200, ["deviceId": "device-1"])
        for id in ["A", "B"] {
            FakeServer.on("GET /api/desktops/\(id)", 200, ["publicKey": Base64URL.encode(key), "fingerprint": keyFingerprint(publicKey: key)])
            FakeServer.on("POST /api/desktops/\(id)/grants", 200, ["grant": ["state": "confirmed"]])
        }
        FakeServer.on("POST /api/auth/logout")
        links = []
        model = AppModel()
        model.makeLink = { [unowned self] config, listener in
            let link = FakeLink(config, listener)
            self.links.append(link)
            return link
        }
        model.gitPollDelay = .zero
    }

    override func tearDown() async throws {
        model.disconnect()
        model = nil
        WorkerAPI.testProtocols = []
    }

    @discardableResult
    private func connect(_ id: String = "A") async -> FakeLink {
        let before = links.count
        model.switchTo(Desktop(["id": id, "name": "Mac \(id)"])!)
        await until("a link to \(id)") { links.count > before }
        let link = links.last!
        link.listener.onStatus(status: .confirmed(permission: "control"))
        await until("confirmed") { model.confirmed }
        link.listener.onState(stateJson: JSON.text(["capabilities": ["gitPush", "approvals"]]))
        await until("capabilities") { model.desktopState["capabilities"] != nil }
        return link
    }

    private func lost() -> Result<String, Error> { .failure(LinkError.SessionEnded) }
    private func refused(_ code: String, _ message: String = "no") -> Result<String, Error> { .failure(LinkError.Desktop(message: message, code: code, retryAfter: nil)) }
    private let pending = Result<String, Error>.success(#"{"pending":true}"#)

    // MARK: Chats

    private func frame(_ link: FakeLink, _ fields: [String: Any]) {
        var frame: [String: Any] = ["order": [String](), "turns": [String]()]
        frame.merge(fields) { _, new in new }
        link.listener.onWatchFrame(rid: link.rids.last!, frameJson: JSON.text(frame))
    }

    private func openChat(_ link: FakeLink, _ backend: LinkBackend) async -> ChatStore {
        let chat = backend.store.page(of: ChatRef(.session, id: "s1", title: "One"))
        backend.open(chat)
        await until("watched") { !link.watches.isEmpty }
        frame(link, ["busy": true])
        await until("working") { chat.isWorking }
        return chat
    }

    func testAFailedStopIsStillSaidWhileTheReplyStreams() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let chat = await openChat(link, backend)
        link.script("session.cancel", [refused("", "the agent would not stop")])
        await chat.run { try await backend.stop(chat) }
        XCTAssertEqual(chat.error, "the agent would not stop")
        frame(link, ["busy": false])
        await until("applied") { !chat.isWorking }
        XCTAssertEqual(chat.error, "the agent would not stop")
    }

    func testALostReplyToAnAnswerIsNotTakenForARefusal() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let chat = await openChat(link, backend)
        frame(link, ["question": ["requestId": 4, "questions": [["id": "q", "prompt": "Which?", "allowCustom": true]]]])
        await until("asked") { chat.items.contains { if case .question = $0.content { true } else { false } } }
        link.answer("session.answerQuestion", lost())
        do {
            try await backend.answer(QuestionRequest(id: "4", questions: []), in: chat, with: nil)
            XCTFail("no error")
        } catch {
            XCTAssertEqual((error as? SendRefused)?.code, "timeout")
        }
    }

    /// A notification tapped while another chat is open.
    func testAChatPutInPlaceOfAnotherIsTheOneThatIsWatched() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: RootView(store: backend.store))
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        func watched(_ id: String) -> Bool { link.watches.contains { $0["conversationId"] as? String == id } }
        backend.store.go(to: .chat(ChatRef(.session, id: "s1", title: "One")))
        await until("the first chat") { watched("s1") }
        backend.store.go(to: .chat(ChatRef(.session, id: "s2", title: "Two")))
        await until("the second chat") { watched("s2") }
    }

    // MARK: Git (I1)

    func testAPendingActionIsAskedAgainWithTheSameIdUntilItsResult() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.script("project.gitAction", [pending, pending, .success(#"{"message":"Done it"}"#)])
        let reply = try await backend.gitAction(project, .generate)
        XCTAssertEqual(reply, GitReply(message: "Done it"))
        let ids = link.requests("project.gitAction").map(\.commandId)
        XCTAssertEqual(ids.count, 3)
        XCTAssertNotNil(ids[0])
        XCTAssertEqual(Set(ids).count, 1)
    }

    func testAComputerThatHasNotAnsweredIsAskedAgainWithTheSameId() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.script("project.gitAction", [refused("", "Desktop did not answer"), .success(#"{"message":"Done it"}"#)])
        let reply = try await backend.gitAction(project, .sync)
        XCTAssertEqual(reply, GitReply(message: "Done it"))
        let ids = link.requests("project.gitAction").map(\.commandId)
        XCTAssertEqual(ids.count, 2)
        XCTAssertEqual(Set(ids).count, 1)
    }

    func testAFailureAfterPendingIsShown() async {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.script("project.gitAction", [pending, refused("", "the hook failed")])
        do { _ = try await backend.gitAction(project, .sync); XCTFail("no error") } catch { XCTAssertEqual(error as? GitFailure, .other("the hook failed")) }
        link.answer("project.gitAction", .success("{}"))
        _ = try? await backend.gitAction(project, .sync)
        let ids = link.requests("project.gitAction").map(\.commandId)
        XCTAssertNotEqual(ids[1], ids[2], "a finished job is not asked for again")
    }

    func testALostAnswerKeepsTheIdOfACommitAndNotOfAGeneratedMessage() async {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.script("project.gitAction", [lost(), refused("timeout"), .success("{}"), .success("{}")])
        for _ in 0..<4 { _ = try? await backend.gitAction(project, .commit(message: "work", push: true)) }
        var ids = link.requests("project.gitAction").map(\.commandId)
        XCTAssertEqual(Set(ids.prefix(3)).count, 1, "the same tap again reads the first run")
        XCTAssertNotEqual(ids[2], ids[3], "after its result, a tap is a new commit")
        link.script("project.gitAction", [lost(), .success("{}")])
        for _ in 0..<2 { _ = try? await backend.gitAction(project, .generate) }
        ids = link.requests("project.gitAction").map(\.commandId)
        XCTAssertNotEqual(ids[4], ids[5])
    }

    func testAnActionStillRunningAtTheLastRoundSaysSoAndKeepsItsId() async throws {
        let link = await connect()
        model.gitRounds = 2
        link.answer("project.gitAction", pending)
        let first = try await model.gitAction(["action": "sync"])
        XCTAssertEqual(first["pending"] as? Bool, true)
        _ = try await model.gitAction(["action": "sync"])
        XCTAssertEqual(Set(link.requests("project.gitAction").map(\.commandId)).count, 1)
    }

    func testASecondTapStartsNoSecondCommit() async {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let store = backend.store
        store.project.open(project)
        link.hold("project.gitAction")
        let first = Task { await store.runGit(project, .commit(message: "work", push: false)) }
        await until("sent") { link.requests("project.gitAction").count == 1 }
        XCTAssertTrue(store.project.working)
        let second = await store.runGit(project, .commit(message: "work", push: true))
        await store.askPush(project, .sync)
        XCTAssertNil(second)
        XCTAssertNil(store.project.sheet)
        XCTAssertEqual(link.requests("project.gitAction").count, 1)
        link.release("project.gitAction")
        _ = await first.value
        XCTAssertFalse(store.project.working)
    }

    // MARK: The vault's calls (M1, M2)

    /// The computer has a receipt for `vault.add` (hhoangg/zptah#347), so only that call carries an id, the same one
    /// until it is answered.
    func testOnlyASaveOfANewEntryKeepsItsCommandId() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.answer("vault.add", lost())
        link.answer("vault.update", refused("timeout"))
        let draft = VaultDraft(name: "New", value: "not-a-real-value")
        for _ in 0..<2 { _ = try? await backend.addVaultEntry(draft) }
        _ = try? await backend.updateVaultEntry(entry, to: VaultDraft(entry))
        let adds = link.requests("vault.add").map(\.commandId)
        XCTAssertEqual(adds.count, 2)
        XCTAssertNotNil(adds[0])
        XCTAssertEqual(adds[0], adds[1])
        XCTAssertEqual(link.requests("vault.update").map(\.commandId), [nil])
    }

    func testWhatTheVaultSendsAndWhatItNeverSends() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        try await backend.addVaultEntry(VaultDraft(name: " New ", value: "not-a-real-value"))
        XCTAssertEqual(link.requests("vault.add").first?.params.keys.sorted(), ["name", "value"])
        var draft = VaultDraft(entry)
        draft.name = "Renamed"
        try await backend.updateVaultEntry(entry, to: draft)
        XCTAssertEqual(link.requests("vault.update").first?.params.keys.sorted(), ["name", "newName"])
        draft.value = VaultSecret("not-a-real-value")
        _ = try? await backend.updateVaultEntry(entry, to: draft)
        draft = VaultDraft(entry)
        draft.origin = "https://other.example"
        _ = try? await backend.updateVaultEntry(entry, to: draft)
        _ = try? await backend.revealVaultEntry(entry)
        _ = try? await backend.removeVaultEntry(entry)
        XCTAssertEqual(link.requests("vault.update").count, 1)
        XCTAssertTrue(link.requests("vault.reveal").isEmpty)
        XCTAssertTrue(link.requests("vault.remove").isEmpty)
    }

    func testALostAnswerSaysItMayBeSavedAndReadsTheListAgain() async {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let store = backend.store
        store.path = [.vault(.list)]
        store.openVaultForm(nil)
        for (error, failure) in [(lost(), VaultFailure.maybeSaved), (refused("timeout"), .maybeSaved), (.failure(LinkError.NotReady), .offline), (refused("read_only"), .lostControl), (refused("", "quoted not-a-real-value"), .notSaved)] {
            link.answer("vault.add", error)
            store.vault.draft = VaultDraft(name: "New", value: "not-a-real-value")
            let lists = link.requests("vault.list").count
            await store.saveVaultForm(editing: nil)
            XCTAssertEqual(store.vault.problem, failure)
            XCTAssertEqual(link.requests("vault.list").count, lists + (failure == .maybeSaved ? 1 : 0))
        }
    }

    // MARK: Clearing on the real app (M3, M16)

    /// A list, a shown value and a typed value, as the pages hold them.
    private func filled(_ store: AppStore) {
        store.path = [.vault(.list)]
        store.openVaultForm(nil)
        store.vault.list = .loaded([entry])
        store.vault.draft = VaultDraft(name: "New", value: "not-a-real-value")
        store.vault.show(VaultSecret("not-a-real-value"), of: entry.id)
    }

    private func nothingLeft(_ store: AppStore, list: Bool = true) -> Bool {
        store.vault.revealed == nil && store.vault.draft.value.isEmpty && (!list || store.vault.list != .loaded([entry]))
    }

    func testEveryLeaveEventClearsTheVault() async {
        enum Event: CaseIterable { case background, lock, switchComputer, signOut, sessionLost, revoked, offline, linkLost, readOnly }
        for event in Event.allCases {
            if !model.signedIn { SessionCookie.store("cookie-1", from: server); model.signedIn = true }
            model.switchTo(nil)
            let link = await connect("A")
            let shown = ShownComputer()
            shown.follow("A", model)
            let store = shown.backend!.store
            await until("online") { store.canAnswerNow }
            filled(store)
            switch event {
            case .background, .lock:
                // Locking the phone is what sends the app to the background.
                NotificationCenter.default.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
            case .switchComputer:
                await connect("B")
                shown.follow("B", model)
            case .signOut: await model.signOut()
            case .sessionLost: link.listener.onStatus(status: .needsLogin)
            case .revoked: link.listener.onStatus(status: .stopped(reason: "revoked", message: ""))
            case .offline: link.listener.onPresence(online: false)
            case .linkLost: link.listener.onStatus(status: .reconnecting(inSeconds: 1))
            case .readOnly: link.listener.onStatus(status: .confirmed(permission: "read"))
            }
            await until("\(event) clears") { nothingLeft(store, list: event != .background && event != .lock) }
            shown.follow(nil, model)
        }
    }

    func testAListThatArrivesAfterTheLinkWentIsDropped() async {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let store = backend.store
        link.hold("vault.list")
        let asked = Task { await store.loadVault() }
        await until("asked") { link.requests("vault.list").count == 1 }
        store.computer.status = .offline
        link.release("vault.list")
        await asked.value
        XCTAssertEqual(store.vault.list, .loading)
    }

    func testTheAppSwitcherHidesAShownValueAndLeavingOrSavingClearsTheRest() async {
        await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let store = backend.store
        filled(store)
        NotificationCenter.default.post(name: UIApplication.willResignActiveNotification, object: nil)
        XCTAssertNil(store.vault.revealed)
        store.path = [.vault(.list)]
        XCTAssertTrue(store.vault.draft.value.isEmpty, "leaving the form")
        store.openVaultForm(nil)
        store.vault.draft = VaultDraft(name: "New", value: "not-a-real-value")
        await store.saveVaultForm(editing: nil)
        XCTAssertTrue(store.vault.draft.value.isEmpty, "saving")
    }

    // MARK: Approvals (the open question)

    /// A password step reaches the phone as a browser card, which carries `answerable`. The computer sends no plain
    /// request for a Mono's chat; should one come while the card list is missing, it offers no Allow.
    func testAMonosChatOffersNoAllowOnAPlainRequest() async {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.answer("mono.browserApprovals", lost())
        let chat = ChatStore(ChatRef(.mono, id: "m1", title: "Atlas"))
        backend.open(chat)
        await until("a watch") { link.rids.count == 1 }
        for _ in 0..<20 { await Task.yield() }
        link.listener.onWatchFrame(rid: link.rids[0], frameJson: JSON.text([
            "order": [String](), "turns": [Any](), "busy": false,
            "approvals": [["requestId": "r1", "label": "Fill the saved password?", "detail": "shop.example", "truncated": false]],
        ]))
        await until("the request") { chat.items.contains { if case .approval = $0.content { true } else { false } } }
        for item in chat.items {
            if case .approval(let request) = item.content { XCTAssertEqual(backend.store.answers(for: request), [.deny]) }
        }
    }
}
