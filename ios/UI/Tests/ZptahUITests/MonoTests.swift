import XCTest
@testable import ZptahUI
@testable import ZptahWire

/// Part 3.6: the memory file, the pages the computer sends, and which browser changes widen access.
final class MonoTests: XCTestCase {
    private func object(_ text: String) throws -> Wire.Object { try XCTUnwrap(JSONSerialization.jsonObject(with: Data(text.utf8)) as? Wire.Object) }

    func testMemoryFacts() {
        let facts = MemoryFact.parse("""
        # Memory
        Free text is not a fact.
        - 2026-12-12 · ✔ Release after a green build. · why it broke once · type decision
        - 2026-12-20 · ? Staging is slow early. · until 2027-01-01
        - ⚠ Load the seed data first.
        - ~~2026-11-01 · ✔ Struck.~~
        - Plain line
        """)
        XCTAssertEqual(facts.map(\.text), ["Release after a green build.", "Staging is slow early.", "Load the seed data first.", "Plain line"])
        XCTAssertEqual(facts.map(\.confidence), [.confirmed, .unverified, .disputed, nil])
        XCTAssertEqual(facts.map(\.meta), ["Decision · Dec 12", "Dec 20", "", ""])
    }

    func testBoardLanes() throws {
        let board = Wire.board(try object("""
        {"items":[{"id":"a","title":"A","state":"doing","needsUser":true,"priority":"high"},
                  {"id":"b","title":"B","state":"waiting","waitingOn":"review"},
                  {"id":"c","title":"C","state":"dropped"},
                  {"id":"d","title":"D"},
                  {"title":"no id"}],"open":3,"closed":1}
        """))
        XCTAssertEqual(board.tasks.map(\.lane), [.needsYou, .waiting, .closed, .todo])
        XCTAssertEqual(board.tasks.map(\.line), ["Waiting for you · high priority", "Waits on review", "Dropped", "Normal priority"])
        XCTAssertEqual([board.open, board.closed], [3, 1])
    }

    func testBrowserPage() throws {
        let browser = try XCTUnwrap(Wire.browser(try object("""
        {"setting":{"enabled":true,"profileId":"p","profileName":"Own","trust":"something-new"},"profiles":[{"id":"p","name":"Own"}]}
        """)))
        XCTAssertEqual(browser.trust, .readOnly, "a level this app does not know reads as the narrowest")
        XCTAssertNil(Wire.browser(try object("{}")))
    }

    func testWhatAsksForAPasskey() {
        var browser = MonoBrowser(enabled: true, trust: .act)
        XCTAssertFalse(MonoBrowserChange.enabled(false).raises(browser))
        XCTAssertTrue(MonoBrowserChange.enabled(true).raises(browser))
        XCTAssertTrue(MonoBrowserChange.trust(.fullAuto).raises(browser))
        XCTAssertFalse(MonoBrowserChange.trust(.readOnly).raises(browser))
        XCTAssertFalse(MonoBrowserChange.block("https://a.example").raises(browser))
        XCTAssertTrue(MonoBrowserChange.unblock("https://a.example").raises(browser))
        XCTAssertFalse(MonoBrowserChange.allow("https://a.example").raises(browser), "the first one narrows")
        browser.allowed = ["https://a.example"]
        XCTAssertTrue(MonoBrowserChange.allow("https://b.example").raises(browser))
        XCTAssertTrue(MonoBrowserChange.disallow("https://a.example").raises(browser), "no list means any site")
    }

    func testUpdatesNeverCarryAccess() {
        XCTAssertEqual(Wire.updateParams(.look(MonoLook(.dino, MonoLook.violet))).keys.sorted(), ["color", "mascot"])
        XCTAssertEqual(Wire.updateParams(.addProject("p"))["addProject"] as? String, "p")
    }
}
