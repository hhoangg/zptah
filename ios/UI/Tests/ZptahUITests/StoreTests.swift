import SwiftUI
import UIKit
import XCTest
import ZptahSampleData
@testable import ZptahUI

@MainActor
final class StoreTests: XCTestCase {
    private func sample(_ scenario: SampleBackend.Scenario = .full) -> SampleBackend { SampleBackend(scenario, delay: .zero) }

    private func approval(_ kind: ApprovalRequest.Kind, in store: AppStore) throws -> ApprovalRequest {
        try XCTUnwrap(store.inbox.compactMap { if case .approval(let request) = $0, request.kind == kind { request } else { nil } }.first)
    }

    func testHomeTextsMatchTheDesign() {
        let store = sample().store
        XCTAssertEqual(store.badge, "3")
        XCTAssertEqual(Format.needsYou(store.inbox.count), "3 things need you")
        XCTAssertEqual(Format.waiting(store.inbox), "2 approvals and 1 question")
    }

    func testAnAnsweredApprovalLeavesTheInbox() async throws {
        let store = sample().store
        await store.answer(try approval(.editFiles, in: store), with: .allowOnce)
        XCTAssertEqual(store.inbox.count, 2)
        XCTAssertEqual(store.badge, "2")
        XCTAssertEqual(store.toast, "Answer sent")
    }

    func testThePolicyHoldsEvenWithoutTheButtons() async throws {
        let store = sample().store
        let payment = try approval(.payment, in: store)
        await store.answer(payment, with: .allowOnce)
        await store.answer(payment, with: .allowForSession)
        XCTAssertEqual(store.inbox.count, 3)
        await store.answer(payment, with: .deny)
        XCTAssertEqual(store.inbox.count, 2)
    }

    func testOfflineAndReadOnlyAnswerNothing() throws {
        for scenario in [SampleBackend.Scenario.offline, .readOnly] {
            let store = sample(scenario).store
            XCTAssertEqual(store.answers(for: try approval(.editFiles, in: store)), [])
        }
    }

    func testASentDraftIsClearedAndBlankIsNotSent() async {
        let backend = sample()
        let chat = ChatStore(ChatRef(.mono, id: "sample-pixel", title: "Pixel"))
        backend.open(chat)
        chat.draft = "  \n"
        await chat.send(with: backend)
        XCTAssertEqual(backend.sent, [])
        chat.draft = " Ship it "
        await chat.send(with: backend)
        XCTAssertEqual(backend.sent, ["Ship it"])
        XCTAssertEqual(chat.draft, "")
    }

    func testAFailedMessageKeepsTheDraft() async {
        let chat = ChatStore(ChatRef(.mono, id: "m", title: "Pixel"))
        chat.draft = "Ship it"
        await chat.send(with: FailingBackend())
        XCTAssertEqual(chat.draft, "Ship it")
        XCTAssertEqual(chat.error, "The computer is offline")
        XCTAssertTrue(chat.canSend)
    }

    func testInboxFilters() {
        let items = sample().store.inbox
        XCTAssertEqual(InboxScreen.filtered(items, .all).count, 3)
        XCTAssertEqual(InboxScreen.filtered(items, .approvals).count, 2)
        XCTAssertEqual(InboxScreen.filtered(items, .questions).count, 1)
    }
}

@MainActor
private final class FailingBackend: Backend {
    func refresh() async {}
    func open(_ chat: ChatStore) {}
    func close(_ chat: ChatStore) {}
    func send(_ text: String, to chat: ChatStore) async throws { throw BackendError("The computer is offline") }
    func stop(_ chat: ChatStore) async throws {}
    func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async throws {}
    func answer(_ question: QuestionRequest, in chat: ChatStore, with answer: QuestionAnswer?) async throws {}
    func switchComputer() {}
}

@MainActor
final class AssetTests: XCTestCase {
    func testEveryIconIsInTheCatalog() {
        for name in IconName.allCases { XCTAssertNotNil(UIImage(named: name.rawValue, in: .zptahUI, with: nil), name.rawValue) }
        XCTAssertNotNil(Bundle.zptahUI.url(forResource: "Hugeicons-LICENSE", withExtension: "txt"))
    }

    func testMascotsAreEightByEight() {
        for mascot in Mascot.allCases {
            XCTAssertEqual(mascot.rows.count, 8, mascot.rawValue)
            XCTAssertTrue(mascot.rows.allSatisfy { $0.count == 8 }, mascot.rawValue)
        }
    }

    func testMonoColours() {
        XCTAssertEqual(Color(hexString: "#f4bf25"), MonoLook.yellow)
        for bad in ["f4bf25", "#f4bf2", "#zzzzzz", "", "#f4bf25ff"] { XCTAssertNil(Color(hexString: bad), bad) }
    }
}

@MainActor
final class WritingTests: XCTestCase {
    private let ref = ChatRef(.mono, id: "m1", title: "Pixel")

    func testAChatIsCalledWhatItIsCalledNow() {
        let store = AppStore(computer: Computer(name: "Mac", status: .online, canControl: true))
        let session = ChatRef(.session, id: "s1", title: "Old name")
        XCTAssertEqual(store.title(of: session), "Old name", "not in the list yet")
        store.sessions = [SessionSummary(id: "s1", title: "New name", project: "shop", place: "main", status: .idle, at: .now)]
        XCTAssertEqual(store.title(of: session), "New name")
    }

    func testWhatIsNotSentStaysForTheNextPageOfTheChat() {
        let store = AppStore(computer: Computer(name: "Mac", status: .online, canControl: true))
        let first = store.page(of: ref)
        first.draft = "half a thought"
        first.replyTo = "that"
        first.attachments = [ComposerAttachment(id: "a", name: "note.txt", mimeType: "text/plain", data: Data("x".utf8))]
        first.questionDraft = QuestionDraft(requestId: "q1")
        let again = store.page(of: ChatRef(.mono, id: "m1", title: "Renamed"))
        XCTAssertNotEqual(again.id, first.id)
        XCTAssertEqual(again.draft, "half a thought")
        XCTAssertEqual(again.replyTo, "that")
        XCTAssertEqual(again.attachments.map(\.id), ["a"])
        XCTAssertEqual(again.questionDraft?.requestId, "q1")
        XCTAssertEqual(store.page(of: ChatRef(.session, id: "m1", title: "Pixel")).draft, "", "another chat")
    }
}
