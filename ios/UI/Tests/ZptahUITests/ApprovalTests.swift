import XCTest
@testable import ZptahUI
import ZptahWire

final class ApprovalTests: XCTestCase {
    private let chat = ChatRef(.mono, id: "m1", title: "Pixel")

    private func request(_ risk: ApprovalRequest.Risk?, kind: ApprovalRequest.Kind = .unknown) -> ApprovalRequest {
        ApprovalRequest(id: "r1", chat: chat, asker: "Pixel", kind: kind, risk: risk, title: "Run", summary: "", detail: "ls", at: nil)
    }

    private func card(_ fields: [String: Any]) -> BrowserApproval {
        var json: [String: Any] = ["id": "c1", "headline": "Send a form", "site": "docs.example", "allowConversation": "Allow in this conversation"]
        json.merge(fields) { _, new in new }
        return Wire.browserApprovals(["cards": [json], "remoteApprovals": true], chat: chat, asker: "Pixel").cards[0]
    }

    func testRiskOfTheWire() {
        XCTAssertNil(ApprovalRequest.Risk.wire(nil))
        XCTAssertEqual(ApprovalRequest.Risk.wire("low"), .low)
        XCTAssertEqual(ApprovalRequest.Risk.wire("payment"), .payment)
        XCTAssertEqual(ApprovalRequest.Risk.wire("something new"), .high)
        XCTAssertEqual(ApprovalRequest.Risk.wire(3), .high)
    }

    func testAlwaysAllowNeedsALowRiskFileEdit() {
        let all = ApprovalPolicy.answers(for: request(.low, kind: .editFiles), canControl: true, supportsAlwaysAllow: true)
        XCTAssertEqual(all, [.deny, .allowOnce, .allowForSession])
        for other in [request(nil, kind: .editFiles), request(.high, kind: .editFiles), request(.low, kind: .command)] {
            XCTAssertEqual(ApprovalPolicy.answers(for: other, canControl: true, supportsAlwaysAllow: true), [.deny, .allowOnce])
        }
    }

    func testPaymentAndCutRequestsAreDenyOnly() {
        XCTAssertEqual(ApprovalPolicy.answers(for: request(.payment), canControl: true, supportsAlwaysAllow: true), [.deny])
        var cut = request(.low, kind: .editFiles)
        cut.truncated = true
        XCTAssertEqual(ApprovalPolicy.answers(for: cut, canControl: true, supportsAlwaysAllow: true), [.deny])
        var there = request(nil)
        there.needsDesktop = true
        XCTAssertEqual(ApprovalPolicy.answers(for: there, canControl: true, supportsAlwaysAllow: false), [.deny])
    }

    func testABrowserCardFollowsAnswerableAndRefusesWhenInDoubt() {
        // Missing `answerable` is no.
        XCTAssertEqual(ApprovalPolicy.answers(for: card([:]), canControl: true, remoteApprovals: true), [.deny])
        XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": false]), canControl: true, remoteApprovals: true), [.deny])
        // Money and vault categories are Deny only even if the computer said answerable.
        for category in ["payment", "credential_entry", "sensitive_site"] {
            XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": true, "categories": [category]]), canControl: true, remoteApprovals: true), [.deny], category)
        }
        // No risk level: no standing permission.
        XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": true]), canControl: true, remoteApprovals: true), [.deny, .allowOnce])
        XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": true, "risk": "low"]), canControl: true, remoteApprovals: true), [.deny, .allowOnce, .allowConversation])
        XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": true]), canControl: true, remoteApprovals: false), [])
        XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": true]), canControl: false, remoteApprovals: true), [])
    }

    func testHiddenCharactersAreMarked() {
        let shown = HiddenText.plain(HiddenText.segments("rm -rf build\u{202E} dist\u{200B}"))
        XCTAssertEqual(shown, "rm -rf build<U+202E> dist<U+200B>")
        XCTAssertEqual(HiddenText.plain(HiddenText.segments("a\n\n\n\n\nb")), "a\n[3 blank lines]\nb")
        XCTAssertTrue(HiddenText.plain(HiddenText.segments("a" + String(repeating: " ", count: 60) + "b")).contains("[60 spaces]"))
        XCTAssertEqual(HiddenText.plain(HiddenText.segments("one\ntwo\tthree")), "one\ntwo\tthree")
    }

    @MainActor func testNeedsDesktopKeepsTheRequestAndTurnsAllowOff() async {
        final class Refusing: Backend {
            func refresh() async {}
            func open(_ chat: ChatStore) {}
            func close(_ chat: ChatStore) {}
            func send(_ text: String, to chat: ChatStore) async throws {}
            func stop(_ chat: ChatStore) async throws {}
            func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async throws { throw SendRefused(code: "needs_desktop", message: "") }
            func answer(_ question: QuestionRequest, in chat: ChatStore, with answer: QuestionAnswer?) async throws {}
            func switchComputer() {}
        }
        let store = AppStore(computer: Computer(name: "Studio Mac", status: .online, canControl: true))
        let backend = Refusing()
        store.backend = backend
        let asked = request(nil)
        store.inbox = [.approval(asked)]
        await store.answer(asked, with: .allowOnce)
        XCTAssertEqual(store.inbox.count, 1)
        XCTAssertEqual(store.state(asked), .needsDesktop)
        XCTAssertEqual(store.answers(for: asked), [.deny])
    }
}
