import XCTest
@testable import ZptahUI
@testable import ZptahWire

@MainActor
private final class FakeComposer: ComposerBackend {
    var refusal: SendRefused?
    private(set) var sent: [OutgoingMessage] = []
    private(set) var commands: [String] = []

    var canRequestControl: Bool { false }
    var canAddToFolder: Bool { false }
    func requestControl() async throws {}
    func refresh() async {}
    func open(_ chat: ChatStore) {}
    func close(_ chat: ChatStore) {}
    func stop(_ chat: ChatStore) async throws {}
    func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async throws {}
    func answer(_ question: QuestionRequest, in chat: ChatStore, with answer: QuestionAnswer?) async throws {}
    func switchComputer() {}
    func send(_ text: String, to chat: ChatStore) async throws { try await send(OutgoingMessage(text: text), to: chat) }
    func send(_ message: OutgoingMessage, to chat: ChatStore) async throws {
        if let refusal, !message.wake { throw refusal }
        sent.append(message)
    }
    func loadCatalog(_ chat: ChatStore) async throws {}
    func loadUsage(_ chat: ChatStore) async throws {}
    func configure(_ change: SessionChange, in chat: ChatStore) async throws {}
    func commands(for chat: ChatStore) async throws -> [SlashItem] { [] }
    func run(_ command: String, enabled: Bool?, text: String?, in chat: ChatStore) async throws -> String? {
        commands.append("\(command) \(text ?? "")")
        return nil
    }
    func handoff(_ chat: ChatStore) async throws -> ChatRef { chat.ref }
    func resumeUsage(_ chat: ChatStore, atReset: Bool, enabled: Bool, wake: Bool) async throws {}
}

@MainActor
final class ComposerTests: XCTestCase {
    private func object(_ text: String) throws -> Wire.Object { try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? Wire.Object) }
    private func file(_ name: String, bytes: Int = 3) -> ComposerAttachment { ComposerAttachment(name: name, mimeType: "text/plain", data: Data(count: bytes)) }

    func testAMessageThatArrivesKeepsTheOneThatWasNotSent() async {
        let backend = FakeComposer()
        let chat = ChatStore(ChatRef(.session, id: "s1", title: "One"))
        backend.refusal = SendRefused(code: "busy")
        chat.draft = "first"
        await chat.send(with: backend)
        backend.refusal = nil
        chat.draft = "second"
        await chat.send(with: backend)
        XCTAssertEqual(chat.unsent?.text, "first")
    }

    func testASecondRefusedMessagePutsTheFirstBackInTheBox() async {
        let backend = FakeComposer()
        let chat = ChatStore(ChatRef(.session, id: "s1", title: "One"))
        backend.refusal = SendRefused(code: "busy")
        chat.draft = "first"
        await chat.send(with: backend)
        chat.draft = "second"
        await chat.send(with: backend)
        XCTAssertEqual(chat.unsent?.text, "second")
        XCTAssertEqual(chat.draft, "first")
    }

    func testLimitsOfOneMessage() {
        let many = AttachmentRules.add((1...12).map { file("\($0)") }, to: [])
        XCTAssertEqual(many.attachments.count, 10)
        XCTAssertEqual(many.notices.map(\.message), ["2 files were left out."])
        let large = AttachmentRules.add([file("small"), file("video.mov", bytes: 7 * 1024 * 1024)], to: [])
        XCTAssertEqual(large.attachments.map(\.name), ["small"])
        XCTAssertEqual(large.notices.map(\.title), ["video.mov is too large"])
        let held = [file("a", bytes: 4 * 1024 * 1024)]
        XCTAssertEqual(AttachmentRules.add([file("b", bytes: 3 * 1024 * 1024)], to: held).attachments.count, 1, "together they are too large")
        XCTAssertEqual(AttachmentRules.scaled(width: 4032, height: 3024).width, 2048)
        XCTAssertEqual(AttachmentRules.scaled(width: 800, height: 600).height, 600)
    }

    func testARefusedMessageIsKept() async {
        let computer = FakeComposer()
        computer.refusal = SendRefused(code: "not_selected")
        let chat = ChatStore(ChatRef(.mono, id: "m", title: "Pixel"))
        chat.draft = "Open a pull request"
        chat.attachments = [file("a")]
        await chat.send(with: computer, computer: "Studio Mac")
        XCTAssertEqual(chat.draft, "")
        XCTAssertTrue(chat.attachments.isEmpty)
        XCTAssertEqual(chat.unsent?.text, "Open a pull request")
        XCTAssertEqual(chat.unsent?.attachments.count, 1)
        XCTAssertEqual(chat.unsent?.problems.map(\.title), ["This project is not shared"])
        XCTAssertNil(chat.sheet)
    }

    func testAWakeIsAskedFirst() async {
        let computer = FakeComposer()
        computer.refusal = SendRefused(code: "wake_required")
        let chat = ChatStore(ChatRef(.session, id: "s", title: "Notes"))
        chat.cloudInstance = "Docker sandbox"
        chat.draft = "Publish"
        await chat.send(with: computer)
        XCTAssertEqual(chat.draft, "Publish", "kept until the user agrees")
        XCTAssertNil(chat.unsent)
        XCTAssertTrue(computer.sent.isEmpty)
        XCTAssertEqual(chat.sheet, .wake(WakeRequest(action: .send(text: "Publish", attachments: []), instance: "Docker sandbox")))
        await chat.deliver("Publish", [], wake: true, with: computer, computer: "Studio Mac")
        XCTAssertEqual(computer.sent.map(\.wake), [true])
    }

    func testADraftGoesAsItsCommand() async {
        let computer = FakeComposer()
        let chat = ChatStore(ChatRef(.session, id: "s", title: "Notes"))
        chat.armed = "draft"
        chat.draft = "Later"
        await chat.send(with: computer)
        XCTAssertEqual(computer.commands, ["draft Later"])
        XCTAssertTrue(computer.sent.isEmpty)
        XCTAssertNil(chat.armed)
        XCTAssertEqual(chat.info, "Draft saved")
    }

    func testCatalog() throws {
        let catalog = try XCTUnwrap(Wire.catalog(try object("""
        {"current":{"harness":"claude","model":"claude:sonnet","modelSettings":{"effort":"high"},"runtimeMode":"supervised"},
         "models":[{"id":"claude:sonnet","harness":"claude","name":"Sonnet","settings":[
            {"id":"effort","kind":"select","value":"medium","options":[{"value":"medium","label":"Medium"},{"value":"high","label":"High"}]},
            {"id":"fast","kind":"toggle","value":"false","options":[]}]},
          {"id":"codex:x","harness":"codex","name":"X","settings":[]}],
         "runtimeModes":[{"id":"supervised","hint":"Asks"},{"id":"full-access","hint":"No"}],
         "accounts":[{"id":"a","provider":"claude","label":"Work","isDefault":true},{"id":"b","provider":"codex","label":"Other"}]}
        """)))
        XCTAssertEqual(catalog.modelLabel, "Sonnet · High")
        XCTAssertEqual(catalog.accessModes.map(\.id), ["supervised"], "a phone never offers full access")
        XCTAssertEqual(catalog.current?.fastKey, "fast")
        XCTAssertFalse(catalog.fast)
        XCTAssertEqual(catalog.account, "a")
        XCTAssertEqual(catalog.usableAccounts.map(\.id), ["a"])
        XCTAssertNil(Wire.catalog([:]))
    }

    func testLimitsUsageCommandsAndContext() throws {
        let limit = try XCTUnwrap(Wire.usageLimit(try object(#"{"token":"t","resetsAt":1800006120000,"resumeAtReset":false,"canResume":false,"canAutoResume":true,"resetLabel":"Resets later","limitation":"x"}"#)))
        XCTAssertTrue(limit.message(now: Date(timeIntervalSince1970: 1_800_000_000)).hasSuffix("in 1h 42m."))
        XCTAssertNil(Wire.usageLimit([:]))
        let usage = Wire.usage(try object(#"{"accounts":{"a":{"meters":[{"usedPercent":12,"reset":"soon"},{"usedPercent":91.4,"reset":"Friday"}]},"b":{"meters":[]}}}"#))
        XCTAssertEqual(usage, ["a": AccountUsage(usedPercent: 91, reset: "Friday")])
        let commands = Wire.commands(try object(#"{"commands":[{"id":"plan","kind":"builtin","label":"Plan","mode":true,"active":true},{"id":"btw","kind":"builtin","label":"Side","mode":true},{"id":"review","kind":"skill","label":"review","available":false,"reason":"Off"}]}"#))
        XCTAssertEqual(commands.map(\.isMode), [true, false, false])
        XCTAssertEqual(commands.map(\.isSkill), [false, false, true])
        XCTAssertEqual(commands[2].reason, "Off")
        let context = try XCTUnwrap(Wire.context(try object(#"{"contextUsed":351000,"contextWindow":1000000,"contextThreshold":400000,"compactWindow":"standard"}"#)))
        XCTAssertEqual(context.percent, 88)
        XCTAssertEqual([context.used, context.threshold, context.window].map(ContextUse.tokens), ["351K", "400K", "1M"])
        XCTAssertNil(Wire.context([:]))
        XCTAssertEqual(SendProblem.of("something_new", computer: "Mac", message: "Boom").message, "Boom")
        XCTAssertEqual(DictationState.append(" and more ", to: "Make it"), "Make it and more")
    }
}
