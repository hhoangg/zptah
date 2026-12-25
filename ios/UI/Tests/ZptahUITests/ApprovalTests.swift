import XCTest
@testable import ZptahSampleData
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

    func testAlwaysAllowNeedsTheComputersOfferOnAFileEdit() {
        var edit = request(.high, kind: .editFiles)
        XCTAssertEqual(ApprovalPolicy.answers(for: edit, canControl: true, supportsAlwaysAllow: true), [.deny, .allowOnce])
        edit.canRemember = true
        XCTAssertEqual(ApprovalPolicy.answers(for: edit, canControl: true, supportsAlwaysAllow: true), [.deny, .allowOnce, .allowForSession])
        var run = request(.low, kind: .command)
        run.canRemember = true
        XCTAssertEqual(ApprovalPolicy.answers(for: run, canControl: true, supportsAlwaysAllow: true), [.deny, .allowOnce])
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
        // A lasting answer is there when the computer offers it, at any level, and never because a card is low.
        for risk in ["low", "medium", "high", nil] {
            var offered: [String: Any] = ["answerable": true]
            offered["risk"] = risk
            XCTAssertEqual(ApprovalPolicy.answers(for: card(offered), canControl: true, remoteApprovals: true), [.deny, .allowOnce, .allowConversation], risk ?? "none")
        }
        XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": true, "risk": "low", "allowConversation": ""]), canControl: true, remoteApprovals: true), [.deny, .allowOnce])
        XCTAssertEqual(ApprovalPolicy.answers(for: card(["answerable": true, "risk": "payment"]), canControl: true, remoteApprovals: true), [.deny])
        // No level at all is high.
        XCTAssertEqual(card([:]).risk, .high)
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

    /// A computer whose answers are chosen, and that says which chats are open.
    @MainActor private final class FakeComputer: ApprovalsBackend {
        var error: Error?
        var sent: [String] = []
        var open: [UUID] = []
        var gate: CheckedContinuation<Void, Never>?
        var holds = false
        func refresh() async {}
        func open(_ chat: ChatStore) { if !open.contains(chat.id) { open.append(chat.id) } }
        func close(_ chat: ChatStore) { open.removeAll { $0 == chat.id } }
        func send(_ text: String, to chat: ChatStore) async throws {
            sent.append(text)
            // Only the first one, so that a second send shows as sent and not as a test that never ends.
            if holds { holds = false; await withCheckedContinuation { gate = $0 } }
            if let error { throw error }
        }
        func stop(_ chat: ChatStore) async throws {}
        func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async throws { if let error { throw error } }
        func answer(_ card: BrowserApproval, with answer: ApprovalPolicy.BrowserAnswer) async throws { if let error { throw error } }
        func answer(_ question: QuestionRequest, in chat: ChatStore, with answer: QuestionAnswer?) async throws {}
        func keepOpen(_ question: QuestionRequest, in chat: ChatStore) async throws {}
        func switchComputer() {}
    }

    @MainActor private func connected() -> (AppStore, FakeComputer) {
        let store = AppStore(computer: Computer(name: "Studio Mac", status: .online, canControl: true))
        let backend = FakeComputer()
        store.backend = backend
        return (store, backend)
    }

    @MainActor func testAnAnswerThatTimedOutLocksTheRequestUntilItIsListedAgain() async {
        let (store, backend) = connected()
        backend.error = SendRefused(code: "timeout", message: "late")
        let asked = request(nil), browser = card(["answerable": true])
        await store.answer(asked, with: .allowOnce)
        await store.answer(browser, with: .allowOnce)
        XCTAssertEqual(store.state(asked), .unconfirmed)
        XCTAssertEqual(store.state(browser), .unconfirmed)
        XCTAssertTrue(AnswerState.unconfirmed.locks && AnswerState.gone.locks && AnswerState.sent.locks)
        XCTAssertFalse(AnswerState.needsDesktop.locks || AnswerState.readOnly.locks)
        store.stillWaits(asked)
        store.stillWaits(browser)
        XCTAssertNil(store.state(asked))
        XCTAssertNil(store.state(browser))
    }

    func testWhatIsNotShownInFullCannotBeAllowed() {
        var long = request(.low, kind: .editFiles)
        long.detail = String(repeating: "a", count: HiddenText.maxDetail)
        XCTAssertEqual(ApprovalPolicy.answers(for: long, canControl: true, supportsAlwaysAllow: false), [.deny, .allowOnce])
        long.detail += "; rm -rf /"
        XCTAssertEqual(ApprovalPolicy.answers(for: long, canControl: true, supportsAlwaysAllow: false), [.deny])
        XCTAssertNotNil(ApprovalPolicy.note(for: long, canControl: true))
        var title = request(nil)
        title.title = String(repeating: "a", count: HiddenText.maxLabel + 1)
        XCTAssertEqual(ApprovalPolicy.answers(for: title, canControl: true, supportsAlwaysAllow: false), [.deny])
        let lines = card(["answerable": true, "lines": [String(repeating: "a", count: HiddenText.maxDetail + 1)]])
        XCTAssertEqual(ApprovalPolicy.answers(for: lines, canControl: true, remoteApprovals: true), [.deny])
    }

    func testRightToLeftLettersDoNotReorderACommand() {
        let shown = HiddenText.plain(HiddenText.inCodeOrder(HiddenText.segments("rm \u{05D0} build\nls")))
        XCTAssertEqual(shown, "\u{202D}rm \u{05D0} build\n\u{202D}ls")
        XCTAssertEqual(HiddenText.plain(HiddenText.inCodeOrder(HiddenText.segments("rm build\nls"))), "rm build\nls")
        // An override the sender put there is a mark, not ours.
        XCTAssertEqual(HiddenText.plain(HiddenText.inCodeOrder(HiddenText.segments("a\u{202D}b"))), "a<U+202D>b")
    }

    func testTheWordsOfABrowserButtonShowHiddenCharacters() {
        let named = card(["allowOnce": "Allow\u{202E}yneD", "deny": ""])
        XCTAssertEqual(named.allowOnce, "Allow<U+202E>yneD")
        XCTAssertEqual(named.deny, "Deny")
    }

    @MainActor func testBrowserAnswersOffLeavesTheOtherRequestsAlone() {
        let (store, _) = connected()
        store.browserApprovals = false
        XCTAssertEqual(store.answers(for: card(["answerable": true])), [])
        XCTAssertEqual(store.answers(for: request(nil)), [.deny, .allowOnce])
    }

    @MainActor func testAPageClosesItsOwnChatWhenItLeavesThePath() {
        let (store, backend) = connected()
        let below = ChatStore(chat), above = ChatStore(chat), again = ChatStore(chat)
        let page = AppStore.Route.approvals(.request(chat, id: "r1"))
        store.path = [.chat(chat)]
        store.connect(below, on: .chat(chat))
        store.path.append(page)
        store.connect(above, on: page)
        XCTAssertEqual(backend.open, [below.id, above.id], "the chat stays connected under the page")
        store.path.append(.chat(chat))
        store.connect(again, on: .chat(chat))
        store.path.removeLast()
        XCTAssertEqual(backend.open, [below.id, above.id], "the same chat a second time")
        store.path.removeLast()
        XCTAssertEqual(backend.open, [below.id])
        store.connect(below, on: .chat(chat))
        XCTAssertEqual(backend.open, [below.id])
        store.path = [.chat(ChatRef(.session, id: "s1", title: "Other"))]
        XCTAssertEqual(backend.open, [], "replaced by another chat")
    }

    @MainActor func testAChoiceIsSentOnce() async {
        let (_, backend) = connected()
        let store = ChatStore(chat)
        backend.holds = true
        let first = Task { await store.reply("Yes", to: "i1", with: backend) }
        while backend.gate == nil { await Task.yield() }
        await store.reply("Yes", to: "i1", with: backend)
        await store.reply("No", to: "i2", with: backend)
        backend.gate?.resume()
        await first.value
        await store.reply("Yes", to: "i1", with: backend)
        XCTAssertEqual(backend.sent, ["Yes"])
        // After a failure the button works again.
        backend.error = BackendError("no")
        await store.reply("Later", to: "i3", with: backend)
        backend.error = nil
        await store.reply("Later", to: "i3", with: backend)
        XCTAssertEqual(backend.sent, ["Yes", "Later", "Later"])
    }

    @MainActor func testALostAnswerSaysMayHaveBeenSent() async {
        let (_, backend) = connected()
        let store = ChatStore(chat)
        for (code, may) in [("timeout", true), ("busy", false)] {
            backend.error = SendRefused(code: code, message: "")
            store.draft = "hi"
            await store.send(with: backend)
            XCTAssertEqual(store.unsent?.mayHaveArrived, may, code)
            store.unsent = nil
        }
    }

    @MainActor func testTheSettingsThatExistOpenAndTheOthersSayNotYet() {
        let (store, _) = connected()
        // A backend without account pages: the rows say they come later rather than opening an empty page.
        store.open(.profile)
        store.open(.vault)
        store.open(.appearance)
        XCTAssertEqual(store.path, [.upcoming("Profile and security"), .upcoming("Vault"), .preferences(.appearance)])
        let sample = SampleBackend().store
        for page in [SettingsPage.notifications, .profile, .connected, .invites] { sample.open(page) }
        XCTAssertEqual(sample.path, [.preferences(.notifications), .preferences(.profile), .preferences(.connected), .preferences(.invites)])
    }
}
