import XCTest
@testable import ZptahSampleData
@testable import ZptahShared
@testable import ZptahUI

/// The findings of the final review of money, data and secrets. Every name is made up.
@MainActor
private final class HeldComputer: ComposerBackend {
    /// One per send, in order; a send past the end is taken.
    var answers: [SendRefused?] = []
    private(set) var sent: [OutgoingMessage] = []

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
        sent.append(message)
        if !answers.isEmpty, let refusal = answers.removeFirst() { throw refusal }
    }
    func loadCatalog(_ chat: ChatStore) async throws {}
    func loadUsage(_ chat: ChatStore) async throws {}
    func configure(_ change: SessionChange, in chat: ChatStore) async throws {}
    func commands(for chat: ChatStore) async throws -> [SlashItem] { [] }
    func run(_ command: String, enabled: Bool?, text: String?, in chat: ChatStore) async throws -> String? { nil }
    func handoff(_ chat: ChatStore) async throws -> ChatRef { chat.ref }
    func resumeUsage(_ chat: ChatStore, atReset: Bool, enabled: Bool, wake: Bool) async throws {}
}

@MainActor
final class FinalReviewTests: XCTestCase {
    private let ref = ChatRef(.session, id: "s1", title: "Notes")
    private let file = ComposerAttachment(name: "a.txt", mimeType: "text/plain", data: Data(count: 3))
    private let timeout = SendRefused(code: "timeout")

    private func stopped(_ chat: ChatStore) { chat.cloud = SessionCloud(kind: "sandbox", instance: "box", state: .stopped) }

    private func chat(_ store: AppStore) -> ChatStore {
        let chat = store.page(of: ref)
        chat.items = [ChatItem(id: "t1/u#0", .user("Ship it"))]
        return chat
    }

    /// "Send and wake", as the sheet does it.
    private func wake(_ chat: ChatStore, _ computer: HeldComputer, _ text: String = "Ship it") async -> Bool? {
        await chat.deliver(text, [file], wake: true, with: computer, computer: "Studio")
    }

    // MARK: F1

    func testTryAgainAfterALostWakeSendRepeatsExactlyIt() async {
        let computer = HeldComputer()
        computer.answers = [timeout]
        let store = AppStore(computer: Computer(name: "Studio", status: .online, canControl: true))
        let chat = chat(store)
        _ = await wake(chat, computer)
        XCTAssertEqual(chat.unsent?.mayHaveArrived, true)
        await chat.retry(with: computer, computer: "Studio")
        XCTAssertEqual(computer.sent.count, 2)
        XCTAssertEqual(computer.sent[0].text, computer.sent[1].text)
        XCTAssertEqual(computer.sent[0].attachments, computer.sent[1].attachments)
        XCTAssertTrue(computer.sent[1].wake)
    }

    func testARefusedRepeatOfALostSendStaysTheSameRequest() async {
        let computer = HeldComputer()
        computer.answers = [timeout, SendRefused(code: "busy")]
        let store = AppStore(computer: Computer(name: "Studio", status: .online, canControl: true))
        let chat = chat(store)
        _ = await wake(chat, computer)
        await chat.retry(with: computer, computer: "Studio")
        XCTAssertEqual(chat.unsent?.mayHaveArrived, true)
        await chat.retry(with: computer, computer: "Studio")
        XCTAssertEqual(computer.sent.map(\.wake), [true, true, true])
    }

    func testAWakeThatWasRefusedAsksAgain() async {
        let computer = HeldComputer()
        computer.answers = [SendRefused(code: "busy"), SendRefused(code: "wake_required")]
        let store = AppStore(computer: Computer(name: "Studio", status: .online, canControl: true))
        let chat = chat(store)
        _ = await wake(chat, computer)
        await chat.retry(with: computer, computer: "Studio")
        XCTAssertEqual(computer.sent.map(\.wake), [true, false], "nothing wakes without a tap on the question")
        XCTAssertNotNil(chat.sheet)
    }

    func testASecondFailureDoesNotPushTheLostSendIntoTheBox() async {
        let computer = HeldComputer()
        computer.answers = [timeout, SendRefused(code: "busy")]
        let store = AppStore(computer: Computer(name: "Studio", status: .online, canControl: true))
        let chat = chat(store)
        _ = await wake(chat, computer)
        chat.draft = "Another one"
        await chat.send(with: computer, computer: "Studio")
        XCTAssertEqual(chat.unsent?.text, "Ship it", "from the box it would be sent as a new message")
        XCTAssertEqual(chat.draft, "Another one")
    }

    // MARK: F2

    private func woken() async -> (AppStore, HeldComputer, ChatStore, Date) {
        let computer = HeldComputer()
        let store = AppStore(computer: Computer(name: "Studio", status: .online, canControl: true))
        let chat = chat(store)
        stopped(chat)
        _ = await wake(chat, computer, "Publish")
        return (store, computer, chat, Date())
    }

    func testAMessageSentWithAWakeIsKeptWhenTheStartFails() async {
        let (store, computer, chat, now) = await woken()
        chat.checkOutbox(now: now + 5)
        XCTAssertNil(chat.unsent, "the instance may still look stopped right after")
        chat.cloud?.state = .starting
        chat.checkOutbox(now: now + 10)
        // The page was left and opened again.
        let again = self.chat(store)
        XCTAssertTrue(again.wakeSent)
        stopped(again)
        again.checkOutbox(now: now + 20)
        XCTAssertEqual(again.unsent?.text, "Publish")
        XCTAssertEqual(again.unsent?.attachments, [file])
        XCTAssertFalse(again.wakeSent)
        XCTAssertEqual(computer.sent.count, 1, "never sent again by itself")
    }

    func testAStartThatNeverShowsOrTakesTooLongIsSaid() async {
        let (_, _, silent, now) = await woken()
        silent.checkOutbox(now: now + 90)
        XCTAssertEqual(silent.unsent?.text, "Publish")

        let (_, _, slow, since) = await woken()
        slow.cloud?.state = .starting
        slow.checkOutbox(now: since + 14 * 60)
        XCTAssertNil(slow.unsent)
        slow.checkOutbox(now: since + 17 * 60)
        XCTAssertEqual(slow.unsent?.mayHaveArrived, true)

        let (_, _, silentRunning, at) = await woken()
        silentRunning.cloud?.state = .available
        silentRunning.checkOutbox(now: at + 10)
        silentRunning.checkOutbox(now: at + 100)
        XCTAssertNil(silentRunning.unsent)
        silentRunning.checkOutbox(now: at + 200)
        XCTAssertEqual(silentRunning.unsent?.text, "Publish")
    }

    func testTheTurnInTheChatEndsTheWait() async {
        let (_, _, chat, now) = await woken()
        chat.cloud?.state = .available
        chat.items.append(ChatItem(id: "t2/u#0", .user("Publish")))
        chat.checkOutbox(now: now + 5)
        XCTAssertNil(chat.writing.waking)
        chat.checkOutbox(now: now + 2000)
        XCTAssertNil(chat.unsent)
    }

    func testAnEarlierTurnWithTheSameWordsDoesNotEndTheWait() async {
        let (_, _, chat, now) = await woken()
        chat.items.insert(ChatItem(id: "t0/u#0", .user("Publish")), at: 0)
        chat.checkOutbox(now: now + 5)
        XCTAssertNotNil(chat.writing.waking)
    }

    func testAnotherMessageDoesNotDropTheOneThatDidNotGo() async {
        let (_, computer, chat, now) = await woken()
        chat.checkOutbox(now: now + 90)
        chat.cloud = nil
        chat.draft = "Something else"
        await chat.send(with: computer, computer: "Studio")
        XCTAssertEqual(chat.unsent?.text, "Publish")
    }

    // MARK: F3 and M3

    private func list(loading: Bool, busy: Bool) -> CloudList {
        CloudList(instances: [CloudInstance(kind: "sandbox", instance: "box", name: "sandbox-box", state: .available, sessions: [.init(id: "s1", title: "One", busy: busy)])], loading: loading)
    }

    private func check(_ backend: SampleBackend, limit: Duration = .seconds(5)) async -> [StopCheck] {
        backend.store.cloud.stopRetry = .milliseconds(1)
        backend.store.cloud.stopLimit = limit
        var said: [StopCheck] = []
        await backend.store.checkBeforeStop { said.append($0) }
        return said
    }

    func testStopWaitsForAReadTheComputerHasFinished() async {
        let backend = SampleBackend(delay: .zero)
        backend.sampleCloudAnswers = [CloudList(instances: [], loading: true), list(loading: true, busy: false)]
        backend.sampleCloud = list(loading: false, busy: true)
        let said = await check(backend)
        XCTAssertEqual(said.first, .checking())
        XCTAssertEqual(said.last, .fresh)
        XCTAssertEqual(said.filter { $0 == .fresh }.count, 1)
        XCTAssertEqual(backend.cloudReads, 3)
        XCTAssertEqual(backend.store.cloud.list?.instances.first?.sessions.first?.busy, true)
    }

    func testStopIsAllowedAfterTheLimitAndSaysItWasNotChecked() async {
        let failing = SampleBackend(delay: .zero)
        failing.sampleCloudFailure = "The cloud request failed"
        let said = await check(failing, limit: .milliseconds(100))
        XCTAssertTrue(said.contains(.checking(failure: "The cloud request failed")), "a failed read is shown at once")
        XCTAssertEqual(said.last, .unchecked(failure: "The cloud request failed"))

        let stuck = SampleBackend(delay: .zero)
        stuck.sampleCloudTakes = .seconds(30)
        let start = ContinuousClock.now
        let last = await check(stuck, limit: .milliseconds(100)).last
        XCTAssertEqual(last, .unchecked())
        XCTAssertLessThan(ContinuousClock.now - start, .seconds(5), "a read that hangs does not keep Stop off")
    }

    // MARK: F4

    func testALostStartIsKeptWholeAndAChangeIsNoticed() async {
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        var draft = NewSessionDraft(projectId: store.projectList[0].id)
        draft.text = "Fix the login test"
        draft.model = "claude-sonnet"
        backend.sampleStartLost = true
        _ = try? await store.startSession(draft)
        XCTAssertEqual(store.unconfirmedStart, draft)
        XCTAssertFalse(store.mayStartAnother(draft))
        var changed = draft
        changed.model = "other"
        XCTAssertTrue(store.mayStartAnother(changed))

        backend.sampleStartLost = false
        backend.sampleStartRefused = "busy"
        _ = try? await store.startSession(draft)
        XCTAssertEqual(store.unconfirmedStart, draft, "a refused repeat says nothing about the first try")

        backend.sampleStartRefused = nil
        _ = try? await store.startSession(draft)
        XCTAssertNil(store.unconfirmedStart)
    }

    func testARefusedStartLeavesNothingToRepeat() async {
        let backend = SampleBackend(delay: .zero)
        backend.sampleStartRefused = "busy"
        _ = try? await backend.store.startSession(NewSessionDraft(projectId: "p"))
        XCTAssertNil(backend.store.unconfirmedStart)
    }

    // MARK: M1

    func testAnArchiveFindsTheInstanceOnAComputerThatStillLoads() async {
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        var now = SampleBackend.now
        store.clock = { now += 10; return now }
        store.cloud.pollEvery = .milliseconds(1)
        store.cloud.stopRetry = .milliseconds(1)
        let session = store.sessions[0]
        backend.sampleCloudAnswers = [CloudList(instances: [], loading: true)]
        backend.sampleCloud = CloudList(instances: [
            CloudInstance(kind: "sandbox", instance: "box", name: "sandbox-box", state: .stopped, sessions: [.init(id: session.id, title: "One")]),
        ])
        store.archiveCloud(session, stop: true)
        let end = Date().addingTimeInterval(10)
        while store.toast == nil || store.toast == "Archive requested", Date() < end { try? await Task.sleep(for: .milliseconds(2)) }
        XCTAssertEqual(store.toast, "Archived. The instance has stopped.")
    }

    // MARK: M2

    func testAReplyToAStoppedInstanceKeepsItsWords() async {
        let computer = FakeComputer()
        computer.failures["conversation.send"] = .refused(code: "wake_required", message: "The instance is stopped")
        let runner = NotificationActionRunner { _ in computer }
        var payload = NotificationPayload(kind: .finished, desktopId: "d", desktopName: "Studio", chat: ref)
        let result = await runner.run(NotificationButton.reply, payload, typed: "And the changelog") { true }
        XCTAssertEqual(result, .init(state: .stopped, text: "And the changelog"))
        XCTAssertEqual(computer.sent, ["conversation.send"], "nothing was woken")
        payload.result = result
        XCTAssertEqual(NotificationPayload.parse(payload.userInfo)?.result, result)
        XCTAssertTrue(NotificationText.alert(payload).body.contains("stopped"))
        XCTAssertFalse(NotificationText.alert(payload).body.contains("changelog"), "the words are not put on the lock screen")
    }
}
