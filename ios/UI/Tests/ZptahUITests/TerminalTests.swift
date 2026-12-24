import XCTest
@testable import ZptahSampleData
@testable import ZptahUI

/// The rules of the terminal (part 4.5): what a shell prints is only text.
@MainActor
final class TerminalTests: XCTestCase {
    func testLinksTitlesAndClipboardWritesAreDroppedAndOnlyTheirTextStays() {
        var buffer = TerminalBuffer()
        buffer.feed("\u{1B}]52;c;c2VjcmV0\u{07}a\u{1B}]8;;https://example.test\u{1B}\\link\u{1B}]8;;\u{1B}\\ \u{1B}]0;title\u{07}b")
        XCTAssertEqual(buffer.text, "alink b")
    }

    func testAnEscapeSplitBetweenTwoReadsStillDoesNothing() {
        var buffer = TerminalBuffer()
        buffer.feed("x\u{1B}]52;c;")
        buffer.feed("c2VjcmV0")
        buffer.feed("\u{07}y\u{1B}[3")
        buffer.feed("1mz")
        XCTAssertEqual(buffer.text, "xyz")
        XCTAssertEqual(buffer.lines[0].last?.ink, .red)
    }

    func testReturnOverwritesAndReorderingMarksAreDropped() {
        var buffer = TerminalBuffer()
        buffer.feed("10%\r99%\nab\u{202E}c\u{8}\u{1B}[K")
        XCTAssertEqual(buffer.text, "99%\nab")
    }

    func testTheScrollbackAndTheLineAreBounded() {
        var buffer = TerminalBuffer()
        buffer.feed(String(repeating: "line\n", count: TerminalBuffer.lineLimit + 50))
        XCTAssertEqual(buffer.lines.count, TerminalBuffer.lineLimit)
        buffer.feed(String(repeating: "x", count: TerminalBuffer.columnLimit * 2))
        XCTAssertTrue(buffer.lines.allSatisfy { $0.count <= TerminalBuffer.columnLimit })
    }

    func testClosingDropsWhatItPrintedAndLateOutputIsIgnored() {
        let state = TerminalState()
        state.terminals = [TerminalInfo(id: "a", project: "p")]
        state.output("secret", of: "a")
        state.remove("a")
        state.output("late", of: "a")
        XCTAssertTrue(state.buffers.isEmpty)
    }

    func testAPhoneCannotHaveAThirdTerminal() async throws {
        let backend = SampleBackend(delay: .zero)
        _ = try await backend.openTerminal(project: "storefront", folder: "Project root")
        _ = try await backend.openTerminal(project: "storefront", folder: "Project root")
        do {
            _ = try await backend.openTerminal(project: "storefront", folder: "Project root")
            XCTFail("a third terminal opened")
        } catch {
            XCTAssertEqual(error as? TerminalRefusal, .tooMany)
        }
    }
}
