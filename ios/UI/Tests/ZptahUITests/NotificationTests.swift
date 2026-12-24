import XCTest
import ZptahUI
@testable import ZptahShared

/// A computer that answers what the test says and keeps what it was asked.
@MainActor
final class FakeComputer: ActionComputer {
    var canControl = true
    var remoteApprovals = true
    var allows = true
    var replies: [String: [String: Any]] = [:]
    var failures: [String: ActionFailure] = [:]
    private(set) var calls: [(method: String, params: [String: Any])] = []
    private(set) var closed = 0

    private(set) var commands: [String] = []

    func request(_ method: String, _ params: [String: Any], command: String) async throws -> [String: Any] {
        calls.append((method, params))
        if !["conversation.read", "mono.browserApprovals"].contains(method) { commands.append(command) }
        if let failure = failures[method] { throw failure }
        return replies[method] ?? [:]
    }

    func mayAllow(_ approval: [String: Any]) -> Bool { allows }
    func close() { closed += 1 }
    var sent: [String] { calls.map(\.method).filter { !["conversation.read", "mono.browserApprovals"].contains($0) } }
}

@MainActor
final class NotificationTests: XCTestCase {
    private let detail = "src/auth/session.ts\n+12 -4"

    private func approval(_ risk: ApprovalRequest.Risk? = .low, kind: NotificationPayload.Kind = .approval) -> NotificationPayload {
        var payload = NotificationPayload(kind: kind, desktopId: "desk-1", desktopName: "Studio Mac", chat: ChatRef(kind == .browser ? .mono : .session, id: "s1", title: "Fix flaky login test"))
        payload.requestId = "r1"
        payload.risk = risk
        payload.label = "Edit 1 file"
        payload.detail = detail
        return payload
    }

    private func question() -> NotificationPayload {
        var payload = NotificationPayload(kind: .question, desktopId: "desk-1", desktopName: "Studio Mac", chat: ChatRef(.session, id: "s1", title: "Fix flaky login test"))
        payload.requestId = "7"
        payload.question = .init(id: "q", prompt: "Which login flow?", options: [.init(id: "a", label: "Passkey"), .init(id: "b", label: "Both")], allowCustom: true)
        return payload
    }

    private func finished() -> NotificationPayload {
        var payload = NotificationPayload(kind: .finished, desktopId: "desk-1", desktopName: "Studio Mac", chat: ChatRef(.session, id: "s1", title: "Write release notes"))
        payload.text = "The notes are ready."
        return payload
    }

    private func waiting(_ risk: Any? = "low", label: String = "Edit 1 file", detail: String? = nil, truncated: Bool = false) -> [String: Any] {
        var approval: [String: Any] = ["requestId": "r1", "label": label, "detail": detail ?? self.detail, "truncated": truncated]
        approval["risk"] = risk
        return ["approvals": [approval]]
    }

    private func runner(_ computer: FakeComputer, connected: @escaping (String) -> Void = { _ in }) -> NotificationActionRunner {
        NotificationActionRunner { connected($0); return computer }
    }

    private func ids(_ payload: NotificationPayload, signedIn: Bool = true, canControl: Bool = true) -> [String] {
        NotificationRules.buttons(payload, signedIn: signedIn, canControl: canControl).map(\.id)
    }

    // MARK: Buttons

    func testAllowIsOnlyOfferedForALowRiskSessionRequest() {
        XCTAssertEqual(ids(approval(.low)), ["ALLOW", "DENY", "OPEN"])
        for risk in [ApprovalRequest.Risk.medium, .high, nil] { XCTAssertEqual(ids(approval(risk)), ["DENY", "OPEN"], "\(String(describing: risk))") }
        XCTAssertEqual(ids(approval(.payment)), ["DENY", "OPEN"])
        var money = approval(.low)
        money.money = true
        XCTAssertEqual(ids(money), ["DENY", "OPEN"])
        XCTAssertEqual(NotificationRules.category(money, canControl: true), .payment)
        XCTAssertEqual(ids(approval(.low, kind: .browser)), ["DENY", "OPEN"])
    }

    func testWhatDoesNotFitCannotBeAllowed() {
        var long = approval()
        long.detail = String(repeating: "a", count: NotificationPayload.maxShownDetail + 1)
        var tall = approval()
        tall.detail = String(repeating: "a\n", count: NotificationPayload.maxShownLines)
        var cut = approval()
        cut.truncated = true
        var hidden = approval()
        hidden.content = false
        for payload in [long, tall, cut, hidden] { XCTAssertFalse(ids(payload).contains("ALLOW")) }
    }

    func testAReadOnlyOrSignedOutPhoneGetsNoButtons() {
        for payload in [approval(), question(), finished()] {
            XCTAssertEqual(ids(payload, canControl: false), [])
            XCTAssertEqual(ids(payload, signedIn: false), [])
        }
    }

    func testWhatUnlocks() {
        for category in NotificationCategory.allCases {
            for button in NotificationRules.buttons(category) { XCTAssertEqual(button.needsUnlock, button.id != "OPEN", button.id) }
        }
        for button in NotificationRules.buttons(question(), signedIn: true, canControl: true) where button.id != "OPEN" {
            XCTAssertTrue(button.action.options.contains(.authenticationRequired), button.id)
        }
    }

    func testAQuestionOffersItsChoicesOnlyWhenOneTapAnswersIt() {
        XCTAssertEqual(ids(question()), ["ANSWER_0", "ANSWER_1", "ANSWER_TEXT", "OPEN"])
        var closed = question()
        closed.question?.allowCustom = false
        XCTAssertEqual(ids(closed), ["ANSWER_0", "ANSWER_1", "OPEN"])
        var two = question()
        two.question?.count = 2
        var many = question()
        many.question?.multiSelect = true
        XCTAssertEqual(ids(two), ["OPEN"])
        XCTAssertEqual(ids(many), ["OPEN"])
    }

    // MARK: The payload

    func testThePayloadSurvivesTheRoundTripAndIsNotTrusted() throws {
        var payload = question()
        payload.risk = .low
        payload.at = 1
        XCTAssertEqual(NotificationPayload.parse(payload.userInfo), payload)
        func parse(_ change: (inout [String: Any]) -> Void) -> NotificationPayload? {
            var json = approval().userInfo[NotificationPayload.key] as! [String: Any]
            change(&json)
            return NotificationPayload.parse([NotificationPayload.key: json])
        }
        XCTAssertNil(NotificationPayload.parse([:]))
        XCTAssertNil(parse { $0["v"] = 2 })
        XCTAssertNil(parse { $0["kind"] = "run" })
        XCTAssertNil(parse { $0["desktop"] = ["id": "../x", "name": "a"] })
        XCTAssertNil(parse { $0["chat"] = ["target": "vault", "id": "s1"] })
        XCTAssertNil(parse { $0["chat"] = ["target": "session", "id": "a/b?c"] })
        XCTAssertEqual(parse { $0["risk"] = "trivial" }?.risk, .high)
        XCTAssertNil(parse { $0["risk"] = nil }?.risk)
        let hidden = parse { $0["content"] = false }
        XCTAssertNil(hidden?.detail)
        XCTAssertNil(hidden?.label)
    }

    func testContentOffShowsOnlyTheComputerAndThatSomethingHappened() {
        var payload = approval()
        payload.content = false
        payload.project = "storefront"
        XCTAssertEqual(NotificationText.alert(payload).title, "Studio Mac")
        XCTAssertEqual(NotificationText.alert(payload).body, "storefront: Needs your input")
        for category in NotificationCategory.allCases { XCTAssertFalse(category.placeholder.contains("Edit")) }
    }

    func testHiddenCharactersDoNotReachTheNotification() {
        var payload = approval()
        payload.summary = "rm \u{202E}txt.exe"
        XCTAssertTrue(NotificationText.alert(payload).body.contains("<U+202E>"))
    }

    func testAHeldNotificationOfASignedOutPhoneShowsNoContent() {
        let words = HeldNotification.words(approval(), signedIn: false, canControl: true, now: Date())
        XCTAssertNil(words.well)
        XCTAssertFalse([words.title, words.subtitle ?? "", HiddenText.plain(words.text), words.note ?? ""].joined().contains("Edit"))
    }

    // MARK: Sending

    func testAllowSendsExactlyTheShownRequestToItsComputerOnce() async {
        let computer = FakeComputer()
        computer.replies["conversation.read"] = waiting()
        var asked: [String] = []
        let runner = runner(computer) { asked.append($0) }
        let result = await runner.run("ALLOW", approval(), typed: nil) { true }
        XCTAssertEqual(result?.state, .allowed)
        XCTAssertEqual(asked, ["desk-1"])
        XCTAssertEqual(computer.sent, ["session.answerApproval"])
        XCTAssertEqual(computer.calls.last?.params["requestId"] as? String, "r1")
        XCTAssertEqual(computer.calls.last?.params["decision"] as? String, "allow")
        let again = await runner.run("ALLOW", approval(), typed: nil) { true }
        let other = await runner.run("DENY", approval(), typed: nil) { true }
        XCTAssertNil(again)
        XCTAssertNil(other)
        XCTAssertEqual(computer.sent.count, 1)
        XCTAssertEqual(computer.closed, 1)
    }

    func testAForgedAllowSendsNothing() async {
        for payload in [approval(.high), approval(nil), approval(.payment), approval(.low, kind: .browser)] {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = waiting()
            let result = await runner(computer).run("ALLOW", payload, typed: nil) { true }
            XCTAssertNotEqual(result?.state, .allowed)
            XCTAssertEqual(computer.sent, [])
        }
    }

    /// A money step marked low risk still has no Allow, also for a button the phone did not draw.
    func testAForgedAllowOfAMoneyStepSendsNothing() async {
        var money = approval(.low)
        money.money = true
        let computer = FakeComputer()
        computer.replies["conversation.read"] = waiting()
        let result = await runner(computer).run("ALLOW", money, typed: nil) { true }
        XCTAssertNotEqual(result?.state, .allowed)
        XCTAssertEqual(computer.sent, [])
    }

    /// The computer reuses request ids: a Deny of one request must not land on another.
    func testADenyOfARequestThatChangedSendsNothing() async {
        for read in [waiting(detail: "rm -rf /"), waiting(label: "Push")] {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = read
            let result = await runner(computer).run("DENY", approval(), typed: nil) { true }
            XCTAssertEqual(result?.state, .alreadyAnswered)
            XCTAssertEqual(computer.sent, [], "\(read)")
        }
    }

    func testTheComputersRequestDecidesNotOnlyThePayload() async {
        let changed: [[String: Any]] = [waiting("high"), waiting(nil), waiting("payment"), waiting(truncated: true), waiting(detail: "rm -rf /"), waiting(label: "Push")]
        for read in changed {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = read
            let result = await runner(computer).run("ALLOW", approval(), typed: nil) { true }
            XCTAssertNotEqual(result?.state, .allowed)
            XCTAssertEqual(computer.sent, [], "\(read)")
        }
        let guarded = FakeComputer()
        guarded.replies["conversation.read"] = waiting()
        guarded.allows = false
        let result = await runner(guarded).run("ALLOW", approval(), typed: nil) { true }
        XCTAssertEqual(result?.state, .needsComputer)
        XCTAssertEqual(guarded.sent, [])
    }

    func testARequestThatIsGoneIsNotAnswered() async {
        let computer = FakeComputer()
        computer.replies["conversation.read"] = ["approvals": []]
        let result = await runner(computer).run("DENY", approval(), typed: nil) { true }
        XCTAssertEqual(result?.state, .alreadyAnswered)
        XCTAssertEqual(computer.sent, [])
    }

    func testReadOnlyApprovalsOffAndSignedOutSendNothing() async {
        for (change, state): ((FakeComputer) -> Void, NotificationOutcome) in [({ $0.canControl = false }, .readOnly), ({ $0.remoteApprovals = false }, .remoteOff)] {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = waiting()
            change(computer)
            let result = await runner(computer).run("ALLOW", approval(), typed: nil) { true }
            XCTAssertEqual(result?.state, state)
            XCTAssertEqual(computer.sent, [])
        }
        let computer = FakeComputer()
        let result = await runner(computer).run("ALLOW", approval(), typed: nil) { false }
        XCTAssertEqual(result?.state, .signedOut)
        XCTAssertEqual(computer.calls.count, 0)
    }

    func testSigningOutWhileItRunsSaysAndSendsNothing() async {
        let computer = FakeComputer()
        computer.replies["conversation.read"] = waiting()
        var asked = 0
        let result = await runner(computer).run("ALLOW", approval(), typed: nil) { asked += 1; return asked < 3 }
        XCTAssertNil(result)
        XCTAssertEqual(computer.sent, [])
    }

    func testOnlyWhatCertainlyDidNotLeaveMayBeTriedAgain() async {
        let offline = NotificationActionRunner { _ in throw ActionFailure.offline }
        let notSent = await offline.run("ALLOW", approval(), typed: nil) { true }
        XCTAssertEqual(notSent?.state, .notSent)
        XCTAssertEqual(notSent?.retry, "ALLOW")

        let computer = FakeComputer()
        computer.replies["conversation.read"] = waiting()
        computer.failures["session.answerApproval"] = .unknown
        let runner = runner(computer)
        let unknown = await runner.run("ALLOW", approval(), typed: nil) { true }
        XCTAssertEqual(unknown?.state, .unknown)
        XCTAssertNil(unknown?.retry)
        // Nothing sends it again by itself, and the same button does not either.
        let again = await runner.run("ALLOW", approval(), typed: nil) { true }
        XCTAssertNil(again)
        XCTAssertEqual(computer.sent.count, 1)
        var replaced = approval()
        replaced.result = unknown
        XCTAssertFalse(ids(replaced).contains("RETRY"))
        let forged = await runner.run("RETRY", replaced, typed: nil) { true }
        XCTAssertNil(forged)
    }

    func testTryAgainSendsAfterTheComputerIsBack() async {
        let computer = FakeComputer()
        computer.replies["conversation.read"] = waiting()
        var online = false
        let runner = NotificationActionRunner { _ in if online { computer } else { throw ActionFailure.offline } }
        var replaced = approval()
        replaced.result = await runner.run("ALLOW", approval(), typed: nil) { true }
        XCTAssertEqual(ids(replaced), ["RETRY", "OPEN"])
        online = true
        let result = await runner.run("RETRY", replaced, typed: nil) { true }
        XCTAssertEqual(result?.state, .allowed)
        XCTAssertEqual(computer.sent, ["session.answerApproval"])
    }

    /// Each decision is its own command: an old receipt must not answer a new one. "Try again" is the same decision.
    func testEveryDecisionHasItsOwnCommandId() async {
        let computer = FakeComputer()
        computer.failures["conversation.send"] = .unknown
        let runner = runner(computer)
        var first = finished()
        first.at = 1
        var next = finished()
        next.at = 2
        _ = await runner.run("REPLY", first, typed: "continue") { true }
        _ = await runner.run("REPLY", next, typed: "continue") { true }
        XCTAssertEqual(Set(computer.commands).count, 2)

        computer.failures["conversation.send"] = .notSent
        var third = finished()
        third.at = 3
        var replaced = third
        replaced.result = await runner.run("REPLY", third, typed: "continue") { true }
        computer.failures = [:]
        let result = await runner.run("RETRY", NotificationPayload.parse(replaced.userInfo)!, typed: nil) { true }
        XCTAssertEqual(result?.state, .replied)
        XCTAssertEqual(computer.commands.count, 4)
        XCTAssertEqual(computer.commands[2], computer.commands[3])
    }

    func testARefusalIsNotCalledDone() async {
        for (code, state) in [("needs_desktop", NotificationOutcome.needsComputer), ("not_pending", .tooLate), ("read_only", .readOnly), ("busy", .failed)] {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = waiting()
            computer.failures["session.answerApproval"] = .refused(code: code, message: "no")
            let result = await runner(computer).run("ALLOW", approval(), typed: nil) { true }
            XCTAssertEqual(result?.state, state, code)
        }
    }

    func testAQuestionIsAnsweredOnlyWhileItIsTheSameOne() async {
        let asked: [String: Any] = ["question": ["requestId": 7, "questions": [["id": "q", "prompt": "Which login flow?", "allowCustom": true, "options": [["id": "a", "label": "Passkey"], ["id": "b", "label": "Both"]]]]]]
        let computer = FakeComputer()
        computer.replies["conversation.read"] = asked
        let result = await runner(computer).run("ANSWER_1", question(), typed: nil) { true }
        XCTAssertEqual(result?.state, .answered)
        XCTAssertEqual(result?.text, "Both")
        let reply = computer.calls.last?.params["reply"] as? [String: Any]
        XCTAssertEqual(reply?["answers"] as? [String: [String]], ["q": ["b"]])

        var other = question()
        other.question?.prompt = "Delete the database?"
        var renamed = question()
        renamed.question?.options[1].label = "Neither"
        for payload in [other, renamed] {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = asked
            let result = await runner(computer).run("ANSWER_1", payload, typed: nil) { true }
            XCTAssertEqual(result?.state, .alreadyAnswered)
            XCTAssertEqual(computer.sent, [])
        }
        let outOfRange = await runner(computer).run("ANSWER_9", question(), typed: nil) { true }
        XCTAssertEqual(outOfRange?.state, .openToAnswer)
    }

    func testAReplyIsSentOnceAndAButtonOfAnotherKindDoesNothing() async {
        let computer = FakeComputer()
        let runner = runner(computer)
        let empty = await runner.run("REPLY", finished(), typed: "  ") { true }
        let allow = await runner.run("ALLOW", finished(), typed: nil) { true }
        XCTAssertEqual(empty?.state, .openToAnswer)
        XCTAssertEqual(allow?.state, .openToAnswer)
        XCTAssertEqual(computer.sent, [])
        let result = await runner.run("REPLY", finished(), typed: "Add the date picker too") { true }
        let again = await runner.run("REPLY", finished(), typed: "Add the date picker too") { true }
        XCTAssertEqual(result?.state, .replied)
        XCTAssertNil(again)
        XCTAssertEqual(computer.sent, ["conversation.send"])
    }

    /// What a desktop answers `mono.browserApprovals` with (`cards_json`), kept with the other samples.
    private func cardReply() throws -> [String: Any] {
        let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../Tests/WireFixtures/samples/browserApprovalsCard.json").standardized
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
    }

    func testABrowserCardCanOnlyBeDenied() async throws {
        let computer = FakeComputer()
        computer.replies["mono.browserApprovals"] = try cardReply()
        var payload = approval(.payment, kind: .browser)
        payload.requestId = "card-1"
        let result = await runner(computer).run("DENY", payload, typed: nil) { true }
        XCTAssertEqual(result?.state, .paymentDenied)
        XCTAssertEqual(computer.sent, ["mono.answerBrowserApproval"])
        XCTAssertEqual(computer.calls.last?.params["approvalId"] as? String, "card-1")
        XCTAssertEqual(computer.calls.last?.params["decision"] as? String, "deny")

        let other = FakeComputer()
        other.replies["mono.browserApprovals"] = try cardReply()
        payload.requestId = "card-2"
        let gone = await runner(other).run("DENY", payload, typed: nil) { true }
        XCTAssertEqual(gone?.state, .alreadyAnswered)
        XCTAssertEqual(other.sent, [])
    }

    // MARK: Ids that are the computer's own words

    private let prompt = "Which login flow should we use?"

    /// A question of Claude as the desktop sends it: the prompt is the question's id, a label its option's id.
    private func claudeQuestion(_ labels: [String]) -> NotificationPayload {
        var payload = question()
        payload.question = .init(id: prompt, prompt: prompt, options: labels.map { .init(id: $0, label: $0) }, allowCustom: true)
        return NotificationPayload.parse(payload.userInfo)!
    }

    private func asked(_ labels: [String]) -> [String: Any] {
        ["question": ["requestId": 7, "questions": [["id": prompt, "prompt": prompt, "allowCustom": true, "multiSelect": false,
                                                     "options": labels.map { ["id": $0, "label": $0, "description": ""] }]]]]]
    }

    func testAClaudeQuestionKeepsEveryChoiceAndTheTypedAnswer() async {
        let labels = ["Yes", "No, wait"]
        let payload = claudeQuestion(labels)
        XCTAssertEqual(payload.question?.options.map(\.id), labels)
        XCTAssertEqual(ids(payload), ["ANSWER_0", "ANSWER_1", "ANSWER_TEXT", "OPEN"])
        for (button, typed, key, value) in [("ANSWER_1", nil, "answers", ["No, wait"] as Any), ("ANSWER_TEXT", "Ask me later", "custom", "Ask me later")] {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = asked(labels)
            let result = await runner(computer).run(button, payload, typed: typed) { true }
            XCTAssertEqual(result?.state, .answered, button)
            let reply = computer.calls.last?.params["reply"] as? [String: Any]
            XCTAssertEqual((reply?[key] as? NSDictionary)?[prompt] as? NSObject, value as? NSObject, button)
        }
    }

    /// Some of the choices alone would mislead: then only Open, and a button pressed anyway is not silent.
    func testAQuestionThatCannotBeShownWholeOffersOnlyOpen() async {
        var long = claudeQuestion(["Yes"])
        long.question?.prompt = String(repeating: "p", count: NotificationPayload.maxPrompt + 1)
        var dropped = question().userInfo[NotificationPayload.key] as! [String: Any]
        var q = dropped["question"] as! [String: Any]
        q["options"] = [["id": "a", "label": "Passkey"], ["id": "b"]]
        dropped["question"] = q
        let payloads = [claudeQuestion((1...7).map { "Choice \($0)" }), claudeQuestion(["Yes", String(repeating: "n", count: 101)]),
                        claudeQuestion(["Yes", String(repeating: "n", count: NotificationPayload.maxOpaqueId + 1)]),
                        NotificationPayload.parse(long.userInfo)!, NotificationPayload.parse([NotificationPayload.key: dropped])!]
        for payload in payloads {
            XCTAssertEqual(ids(payload), ["OPEN"])
            XCTAssertEqual(NotificationRules.category(payload, canControl: true), .open)
            for button in ["ANSWER_0", "ANSWER_TEXT"] {
                let computer = FakeComputer()
                let result = await runner(computer).run(button, payload, typed: "Yes") { true }
                XCTAssertEqual(result?.state, .openToAnswer, button)
                XCTAssertEqual(computer.calls.count, 0)
            }
        }
        var replaced = payloads[0]
        replaced.result = .init(state: .openToAnswer)
        XCTAssertEqual(NotificationText.alert(replaced).title, "Not sent")
        XCTAssertEqual(ids(replaced), ["OPEN"])
    }

    func testAQuestionThatEndedIsTooLate() async {
        for message in ["This question was already answered", "That question is no longer waiting for an answer", "The provider is no longer waiting for this answer"] {
            let computer = FakeComputer()
            computer.replies["conversation.read"] = asked(["Yes"])
            computer.failures["session.answerQuestion"] = .refused(code: "", message: message)
            let result = await runner(computer).run("ANSWER_0", claudeQuestion(["Yes"]), typed: nil) { true }
            XCTAssertEqual(result?.state, .tooLate, message)
        }
    }

    /// The notification carries a long request cut; it is still the same request.
    func testALongRequestCanStillBeDenied() async {
        let detail = String(repeating: "d", count: HiddenText.maxDetail + 500), label = String(repeating: "l", count: 900)
        var payload = approval()
        payload.label = label
        payload.detail = detail
        let computer = FakeComputer()
        computer.replies["conversation.read"] = waiting(label: label, detail: detail)
        let result = await runner(computer).run("DENY", NotificationPayload.parse(payload.userInfo)!, typed: nil) { true }
        XCTAssertEqual(result?.state, .denied)
    }

    // MARK: Allow only with the request in front

    func testAllowIsOnlyOfferedWhereTheAlertItselfShowsTheWholeRequest() {
        var command = approval()
        command.label = "Run a command"
        command.summary = "Claude wants to run a command."
        command.detail = "git push --force origin main\nrm -rf build"
        XCTAssertEqual(NotificationRules.category(command, canControl: true), .approvalLow)
        XCTAssertTrue(NotificationText.alert(command).body.contains(command.detail!))
        var long = command
        long.detail = String(repeating: "a", count: NotificationPayload.maxShownDetail + 1)
        XCTAssertEqual(NotificationRules.category(long, canControl: true), .approval)
        XCTAssertFalse(NotificationText.alert(long).body.contains("aaaa"))
        var hidden = command
        hidden.detail = "rm \u{202E}txt.exe"
        XCTAssertTrue(NotificationText.alert(hidden).body.contains("<U+202E>"))
        XCTAssertFalse(NotificationText.alert(approval(.high)).body.contains(detail))
    }

    // MARK: Where a tap goes

    func testActivityLinksOnlyNameKnownPlaces() {
        let link = ActivityLink(target: "session", chatId: "s1", desktopId: "desk-1", destination: .answer)
        XCTAssertEqual(ActivityLink(link.url), link)
        for text in ["zptah://open/vault/s1?desktop=d&to=open", "zptah://open/session/s1?desktop=d&to=allow", "zptah://open/session/s1?to=open",
                     "zptah://open/session/a%2Fb?desktop=d&to=open", "https://open/session/s1?desktop=d&to=open", "zptah://session/s1"] {
            XCTAssertNil(ActivityLink(URL(string: text)!), text)
        }
    }

    func testATurnFollowsTheListAndOnlyEndsOnce() {
        let start = TurnActivity.State(phase: .running, line: nil, startedAt: 1000)
        let at = { (seconds: Double) in Date(timeIntervalSince1970: 1000 + seconds) }
        XCTAssertNil(TurnProgress.next(start, busy: false, waiting: false, question: nil, sawBusy: false, now: at(5)))
        XCTAssertEqual(TurnProgress.next(start, busy: true, waiting: true, question: "Which?", sawBusy: true, now: at(60))?.phase, .waiting)
        let done = TurnProgress.next(start, busy: false, waiting: false, question: nil, sawBusy: true, now: at(60))
        XCTAssertEqual(done?.phase, .finished)
        XCTAssertNil(done?.line)
        XCTAssertNil(TurnProgress.next(done!, busy: true, waiting: false, question: nil, sawBusy: true, now: at(90)))
    }

    @MainActor
    func testNamesAndTextOffKeepsNamesOutOfALiveActivity() {
        let turn = TurnActivity(desktopId: "A", desktopName: "Mac A", target: "session", chatId: "s1", title: "Fix login", project: "web")
        let state = TurnActivity.State(phase: .waiting, line: "Which branch?", startedAt: 1000)
        XCTAssertEqual(TurnActivityParts(turn: turn, state: state, hide: false).line, "Which branch?")
        let off = TurnActivityParts(turn: turn, state: state, hide: false, namesOff: true)
        XCTAssertEqual(off.names.title, "A session")
        XCTAssertEqual(off.names.place, "zptah")
        XCTAssertEqual(off.line, "Waits for you")
    }

    /// iOS redaction does not cover a Live Activity while access when locked is allowed, so the card names nothing.
    @MainActor
    func testHideWhileLockedKeepsNamesOffTheLockScreenCard() {
        let turn = TurnActivity(desktopId: "A", desktopName: "Mac A", target: "session", chatId: "s1", title: "Fix login", project: "web")
        let state = TurnActivity.State(phase: .waiting, line: "Which branch?", startedAt: 1000)
        let hidden = TurnActivityParts(turn: turn, state: state, hide: true)
        XCTAssertEqual(hidden.onLockScreen.names.title, "A session")
        XCTAssertEqual(hidden.onLockScreen.names.place, "zptah")
        XCTAssertEqual(hidden.onLockScreen.line, "Waits for you")
        // The island is only seen unlocked.
        XCTAssertEqual(hidden.names.title, "Fix login")
        let shown = TurnActivityParts(turn: turn, state: state, hide: false).onLockScreen
        XCTAssertEqual(shown.names.title, "Fix login")
        XCTAssertEqual(shown.line, "Which branch?")
    }

    // MARK: Sample pushes

    /// `scripts/push-samples` is what a sender is written against: the app must read each one, and its category and words
    /// must be the ones the app itself would use.
    func testTheSamplePushesAreWhatTheAppExpects() throws {
        let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../scripts/push-samples").standardized
        let files = try FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil).filter { $0.pathExtension == "apns" }
        XCTAssertEqual(files.count, 8)
        for file in files {
            let json = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
            let aps = try XCTUnwrap(json["aps"] as? [String: Any])
            let alert = try XCTUnwrap(aps["alert"] as? [String: String])
            let payload = try XCTUnwrap(NotificationPayload.parse(json), file.lastPathComponent)
            XCTAssertEqual(aps["category"] as? String, NotificationRules.category(payload, canControl: true).rawValue, file.lastPathComponent)
            XCTAssertEqual(alert["title"], NotificationText.alert(payload).title, file.lastPathComponent)
            XCTAssertEqual(alert["body"], NotificationText.alert(payload).body, file.lastPathComponent)
        }
    }
}
