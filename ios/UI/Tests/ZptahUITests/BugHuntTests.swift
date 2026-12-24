import SwiftUI
import XCTest
import ZptahGroup
import ZptahSampleData
@testable import ZptahUI

/// What the last bug hunt found: typed words that were lost, and a long value that pushed a row off the screen.
@MainActor
final class BugHuntTests: XCTestCase {
    private let ref = ChatRef(.session, id: "s1", title: "One")

    func testWordsFromAnotherPageGoAfterWhatIsTyped() {
        let store = AppStore(computer: Computer(name: "Mac", status: .online, canControl: true))
        let chat = ChatStore(ref)
        chat.draft = "my own words"
        store.drafts[ref] = "the bug report"
        XCTAssertTrue(chat.takeDraft(of: store))
        XCTAssertEqual(chat.draft, "my own words\n\nthe bug report")
        XCTAssertFalse(chat.takeDraft(of: store))
    }

    func testATaskNoteStaysUntilTheComputerHasIt() async throws {
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        let board = try await backend.board(of: "m1")
        let task = try XCTUnwrap(board.tasks.first)
        let note = TaskNoteDraft()
        note.writing = true
        note.text = "check the logs"
        backend.sampleUnreachable = true
        await note.add(to: task.id, of: "m1", in: store)
        XCTAssertEqual(note.text, "check the logs")
        XCTAssertTrue(note.writing)
        XCTAssertNotNil(note.problem)
        backend.sampleUnreachable = false
        await note.add(to: task.id, of: "m1", in: store)
        XCTAssertEqual(note.text, "")
        XCTAssertFalse(note.writing)
        XCTAssertNil(note.problem)
    }

    func testAFormWithANameStaysWhenItCannotBeSaved() async {
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        backend.sampleUnreachable = true
        store.account.sheet = .displayName
        store.accountChange { try await $0.setDisplayName("Sam") }
        for _ in 0..<200 where store.account.problem == nil { try? await Task.sleep(for: .milliseconds(5)) }
        XCTAssertNotNil(store.account.problem)
        XCTAssertEqual(store.account.sheet, .displayName)
    }

    func testALongValueDoesNotMakeARowWiderThanTheScreen() {
        let row = ListRow(icon: .edit, title: "Name", value: String(repeating: "a very long passkey name ", count: 4))
        let size = UIHostingController(rootView: row).sizeThatFits(in: CGSize(width: 375, height: 800))
        XCTAssertLessThanOrEqual(size.width, 375)
    }

    func testAWidgetOfOneComputerOpensThatComputer() {
        let computer = SampleWidgets.computer()
        let face = WidgetFace.of(state: SampleWidgets.state(computer), options: WidgetOptions(), computer: nil, now: SampleBackend.now, concealed: false)
        for subject in [WidgetSubject.running, .needsYou, .overview] {
            XCTAssertEqual(DeepLinks.computer(of: ZptahWidgetView.url(subject: subject, face: face)), computer.id)
        }
    }
}
