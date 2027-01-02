import XCTest
@testable import Zptah
@testable import ZptahUI

/// The findings of the review of Cloud and Account, on the real app's code path: `AppModel` and `LinkBackend` over a
/// link the test controls. Nothing real is started or stopped.
@MainActor
final class CloudReviewAppTests: XCTestCase {
    private var model: AppModel!
    private var links: [FakeLink] = []
    private let server = "https://zptah.test"
    private let key = Data(repeating: 7, count: 32)
    private let project = ProjectRef(projectId: "p1", name: "shop")

    override func setUp() async throws {
        FakeServer.reset()
        WorkerAPI.testProtocols = [FakeServer.self]
        for name in ["deviceId", "owner", "lastDesktopId", "lastHandle", "keepAlive"] { UserDefaults.standard.removeObject(forKey: name) }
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
        model.gitPollDelay = .zero
    }

    override func tearDown() async throws {
        model.disconnect()
        model = nil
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

    // MARK: Who was interrupted (I2)

    func testAStopFromAChatKeepsTheComputersWarning() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let warning = "Sessions that were working on this were interrupted: One"
        link.answer("cloud.stop", .success(JSON.text(["stopped": true, "warning": warning])))
        let said = try await backend.stop(session: "s1")
        XCTAssertEqual(said, warning)
    }

    // MARK: Command ids (I1)

    func testEveryStopIsNewAndAStartKeepsItsId() async throws {
        let link = await connect()
        for method in ["cloud.stop", "cloud.resume"] {
            link.answer(method, .failure(LinkError.SessionEnded))
            for _ in 0..<2 { _ = try? await model.request(method, ["sessionId": "s1"]) }
        }
        let stops = link.requests("cloud.stop").map(\.commandId)
        XCTAssertNotNil(stops[0])
        XCTAssertNotEqual(stops[0], stops[1], "a stop tried again must be run again")
        let resumes = link.requests("cloud.resume").map(\.commandId)
        XCTAssertNotNil(resumes[0])
        XCTAssertEqual(resumes[0], resumes[1], "a lost answer must not start it twice")
    }

    // MARK: A call without an answer (M1)

    func testACallTheComputerDidNotAnswerMayHaveBeenDone() {
        XCTAssertEqual((LinkBackend.refusal(lost) as? SendRefused)?.code, "timeout")
    }

    func testAVaultEntryTheComputerDidNotAnswerMayBeSaved() async {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        link.answer("vault.add", .failure(lost))
        do {
            try await backend.addVaultEntry(VaultDraft(name: "Staging", value: "not a real value", origin: "https://shop.example", username: "u"))
            XCTFail("saved")
        } catch {
            XCTAssertEqual((error as? VaultError)?.failure, .maybeSaved)
        }
    }

    // MARK: A commit and push that failed (PR #347)

    private func commitIds(detached: Bool?, message: String, code: String? = "git") async -> [String?] {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        var git: [String: Any] = ["branch": "main"]
        if let detached { git["detached"] = detached }
        link.answer("project.git", .success(JSON.text(git)))
        _ = try? await backend.projectGit(project)
        link.answer("project.gitAction", .failure(LinkError.Desktop(message: message, code: code, retryAfter: nil)))
        for _ in 0..<2 { _ = try? await model.gitAction(["projectId": "p1", "action": "commit", "message": "m"]) }
        return link.requests("project.gitAction").map(\.commandId)
    }

    func testAFailedPushGoesOnUnderTheSameIdOnANewerComputer() async {
        let ids = await commitIds(detached: false, message: "failed to push some refs")
        XCTAssertEqual(ids.count, 2)
        XCTAssertEqual(ids[0], ids[1])
    }

    func testAnOlderComputerGetsANewIdAfterAFailure() async {
        let ids = await commitIds(detached: nil, message: "failed to push some refs")
        XCTAssertNotEqual(ids[0], ids[1])
    }

    func testACommitThatCannotGoOnGetsANewId() async {
        let coded = await commitIds(detached: false, message: "Any words", code: "commit_already_made")
        XCTAssertNotEqual(coded[0], coded[1])
    }

    /// A computer that sends no code is told apart by its words.
    func testACommitThatCannotGoOnIsKnownByItsWordsWithoutACode() async {
        let worded = await commitIds(detached: false, message: "The commit was already made, and the branch has moved since.", code: nil)
        XCTAssertNotEqual(worded[0], worded[1])
    }

    /// With a code, the wording is not read: git's own text could start the same way.
    func testTheWordingIsNotReadFromARefusalWithACode() async {
        let ids = await commitIds(detached: false, message: "The commit was already made, said a hook.", code: "git")
        XCTAssertEqual(ids[0], ids[1])
    }

    private func commit(_ head: String) -> [String: Any] {
        ["projectId": "p1", "action": "commit", "message": "m", "push": true, "expectedBranch": "main", "expectedHead": head]
    }

    private func pushTries(_ message: String, code: String? = "git", heads: [String] = ["a1", "b2"], staged: Bool = false) async -> [FakeLink.Request] {
        let link = await connect()
        model.gitResumes = true
        link.answer("project.gitAction", .failure(LinkError.Desktop(message: message, code: code, retryAfter: nil)))
        for head in heads { _ = try? await model.gitAction(commit(head), staged: staged) }
        return link.requests("project.gitAction")
    }

    func testAPushTriedAgainAfterItsOwnCommitIsSentAsFirstConfirmed() async {
        let sent = await pushTries("failed to push some refs")
        XCTAssertEqual(sent.map(\.commandId).first, sent.map(\.commandId).last)
        XCTAssertEqual(sent.map { $0.params["expectedHead"] as? String }, ["a1", "a1"])
    }

    func testARefusalForAMovedRepositoryEndsTheCommand() async {
        let sent = await pushTries("Any words", code: "repository_changed")
        XCTAssertNotEqual(sent.first?.commandId, sent.last?.commandId)
        XCTAssertEqual(sent.map { $0.params["expectedHead"] as? String }, ["a1", "b2"])
    }

    func testARefusalForAMovedRepositoryIsKnownByItsWordsWithoutACode() async {
        let sent = await pushTries("The repository changed: it is on another branch or commit now.", code: nil)
        XCTAssertNotEqual(sent.first?.commandId, sent.last?.commandId)
    }

    /// A lost answer, then new files staged: the same words again are a new commit, not the old one's success.
    func testNewlyStagedFilesAfterTheCommitMovedMakeANewCommand() async {
        let sent = await pushTries("Desktop did not finish", code: "timeout", staged: true)
        XCTAssertNotEqual(sent.first?.commandId, sent.last?.commandId)
        XCTAssertEqual(sent.map { $0.params["expectedHead"] as? String }, ["a1", "b2"])
    }

    func testStagedFilesOnTheSameCommitKeepTheCommand() async {
        let sent = await pushTries("Desktop did not finish", code: "timeout", heads: ["a1", "a1"], staged: true)
        XCTAssertEqual(sent.first?.commandId, sent.last?.commandId)
    }

    // MARK: Archiving (I5)

    func testAnArchivedCloudSessionIsGoneOnlyWhenNoPageHasIt() async throws {
        let link = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        var session = SessionSummary(id: "s1", title: "One", project: "shop", place: "cloud", status: .idle, at: .now)
        session.projectId = "p1"
        link.script("sessions.list", [
            .success(JSON.text(["sessions": [["id": "other"]], "hasMore": true])),
            .success(JSON.text(["sessions": [["id": "s1"]]])),
        ])
        let found = try await backend.isListed(session)
        XCTAssertEqual(found, true)
        XCTAssertEqual(link.requests("sessions.list").last?.params["offset"] as? Int, 1)
        link.answer("sessions.list", .success(JSON.text(["sessions": [["id": "other"]]])))
        let gone = try await backend.isListed(session)
        XCTAssertEqual(gone, false)
    }

    // MARK: Read only that is only asked for (I7)

    func testAPhoneHasControlUntilItsGrantSaysRead() async throws {
        _ = await connect()
        let backend = LinkBackend(model: model)
        defer { backend.close() }
        let grant: [String: Any] = ["deviceId": "device-2", "deviceName": "Tablet", "state": "confirmed", "permission": "control", "requestedPermission": "read"]
        FakeServer.on("GET /api/desktops/A/grants", 200, ["grants": [grant]])
        let devices = try await backend.devices().devices
        XCTAssertEqual(devices.first?.access, .control)
        XCTAssertEqual(devices.first?.requestedRead, true)
    }

    // MARK: Leaving the account (M10 to M14)

    func testSigningOutStopsKeepingAliveAndDropsTheDefaults() async {
        model.signedIn = true
        model.setKeepAlive(true)
        XCTAssertTrue(model.keepAlive.wanted)
        SessionDefault.write(SessionDefault(model: "m"), for: "A")
        await model.signOut()
        XCTAssertFalse(model.keepAlive.wanted)
        XCTAssertEqual(SessionDefault.read("A"), SessionDefault())
        XCTAssertNil(model.signInNotice)
    }

    func testASignOutTheServerDidNotHearIsSaid() async {
        FakeServer.on("POST /api/auth/logout", 500)
        model.signedIn = true
        await model.signOut()
        XCTAssertFalse(model.signedIn)
        XCTAssertTrue(model.signInNotice?.contains("may still list this phone") == true)
    }

    func testAForgottenComputerLeavesNoDefaultAndIsNotOpenedAgain() {
        model.prefs.lastDesktopId = "A"
        SessionDefault.write(SessionDefault(model: "m"), for: "A")
        SessionDefault.write(SessionDefault(model: "n"), for: "B")
        model.forgetLocal("A")
        XCTAssertNil(model.prefs.lastDesktopId)
        XCTAssertEqual(SessionDefault.read("A"), SessionDefault())
        XCTAssertEqual(SessionDefault.read("B").model, "n")
        SessionDefault.clear()
    }
}
