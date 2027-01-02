import SwiftUI
import XCTest
@testable import Zptah
@testable import ZptahUI

/// Switching computers while something is on its way, and a long chat that is opened and left, on the real app's
/// code: `AppModel`, `ShownComputer` and `LinkBackend` over a link the test controls, with the screens on a window.
@MainActor
final class MidActionAppTests: XCTestCase {
    private var model: AppModel!
    private var links: [FakeLink] = []
    private var shown = ShownComputer()
    private var window: UIWindow?
    private let server = "https://zptah.test"
    private let key = Data(repeating: 7, count: 32)
    private let ref = ChatRef(.session, id: "s1", title: "One")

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
        shown = ShownComputer()
        model = AppModel()
        model.makeLink = { [unowned self] config, listener in
            let link = FakeLink(config, listener)
            self.links.append(link)
            return link
        }
    }

    override func tearDown() async throws {
        window?.isHidden = true
        window = nil
        shown.follow(nil, model)
        model.disconnect()
        model = nil
        WorkerAPI.testProtocols = []
    }

    /// Picks a computer, as the switcher does, and puts its screens on the window.
    private func show(_ id: String) async throws -> (FakeLink, LinkBackend) {
        let before = links.count
        model.switchTo(Desktop(["id": id, "name": "Mac \(id)"])!)
        await until("a link to \(id)") { links.count > before }
        let link = links.last!
        link.listener.onStatus(status: .confirmed(permission: "control"))
        await until("confirmed") { model.confirmed }
        shown.follow(id, model)
        let backend = try XCTUnwrap(shown.backend)
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = self.window ?? UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: ZptahUI.RootView(store: backend.store).id(backend.id))
        window.makeKeyAndVisible()
        self.window = window
        return (link, backend)
    }

    private func openChat(_ link: FakeLink, _ backend: LinkBackend) async {
        let before = link.watches.count
        backend.store.go(to: .chat(ref))
        await until("watched") { link.watches.count > before }
    }

    func testAMessageOnItsWayStaysWithItsComputerWhenAnotherIsPicked() async throws {
        let (a, backendA) = try await show("A")
        await openChat(a, backendA)
        a.hold("conversation.send")
        let chat = try XCTUnwrap(backendA.chats.values.first?.store)
        chat.draft = "only for A"
        let sending = Task { await chat.send(with: backendA) }
        await until("on its way") { !a.requests("conversation.send").isEmpty }

        let (b, backendB) = try await show("B")
        await openChat(b, backendB)
        XCTAssertEqual(backendB.store.page(of: ref).draft, "", "the chat of the same name on B has nothing of A's")
        a.answer("conversation.send", .failure(LinkError.SessionEnded))
        a.release("conversation.send")
        await sending.value
        XCTAssertTrue(b.requests("conversation.send").isEmpty)
        XCTAssertNil(backendB.store.toast, "nothing is reported on B")
        XCTAssertNil(backendB.store.page(of: ref).unsent)

        let (_, again) = try await show("A")
        let back = again.store.page(of: ref)
        let kept = [back.draft, back.unsent?.text ?? ""]
        XCTAssertTrue(kept.contains("only for A"), "the words are not lost: \(kept)")
        XCTAssertFalse(back.sending)
    }

    func testAnApprovalOnItsWayIsNotSentAgainOrElsewhereWhenAnotherComputerIsPicked() async throws {
        let (a, backendA) = try await show("A")
        await openChat(a, backendA)
        a.listener.onWatchFrame(rid: a.rids.last!, frameJson: JSON.text([
            "order": [String](), "turns": [String](),
            "approvals": [["requestId": "r1", "label": "Edit 1 file", "detail": "a.txt", "risk": "low"]],
        ]))
        func asked() -> ApprovalRequest? {
            backendA.chats.values.first?.store?.items.lazy.compactMap { if case .approval(let request) = $0.content { request } else { nil } }.first
        }
        await until("asked") { asked() != nil }
        let request = try XCTUnwrap(asked())
        XCTAssertTrue(backendA.store.answers(for: request).contains(.allowOnce))
        a.hold("session.answerApproval")
        let answering = Task { await backendA.store.answer(request, with: .allowOnce) }
        await until("on its way") { !a.requests("session.answerApproval").isEmpty }

        let (b, backendB) = try await show("B")
        a.answer("session.answerApproval", .failure(LinkError.SessionEnded))
        a.release("session.answerApproval")
        await answering.value
        XCTAssertEqual(a.requests("session.answerApproval").count, 1)
        XCTAssertTrue(b.requests("session.answerApproval").isEmpty)
        XCTAssertNil(backendB.store.toast)
        XCTAssertNil(backendB.store.succeeded)
    }

    private func turn(_ n: Int) -> [String: Any] {
        ["id": "t\(n)", "items": [["id": "t\(n)-a", "type": "assistant", "text": String(repeating: "A long line of a reply. ", count: 40)]]]
    }

    private func footprint() -> Int {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let result = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
        }
        return result == KERN_SUCCESS ? Int(info.phys_footprint) / 1_048_576 : -1
    }

    /// 600 turns of about 1 KB each, streamed to an open chat, left and opened again, ten times over.
    func testALongChatIsLetGoWhenItIsLeft() async throws {
        let (link, backend) = try await show("A")
        let turns = (0..<600).map(turn)
        let frame = JSON.text(["order": turns.map { $0["id"] as! String }, "turns": turns])
        var after: [Int] = []
        for round in 0..<10 {
            await openChat(link, backend)
            link.listener.onWatchFrame(rid: link.rids.last!, frameJson: frame)
            weak var chat = backend.chats.values.first?.store
            await until("shown \(round)") { (chat?.items.count ?? 0) >= 600 }
            try await Task.sleep(nanoseconds: 300_000_000)
            backend.store.path = []
            await until("let go \(round)") { chat == nil }
            XCTAssertEqual(link.stopped.count, round + 1)
            after.append(footprint())
        }
        let report = "memory in MB after each round: \(after)"
        print(report)
        add(XCTAttachment(string: report))
        XCTAssertLessThan(after[9] - after[2], 60, report)
    }
}
