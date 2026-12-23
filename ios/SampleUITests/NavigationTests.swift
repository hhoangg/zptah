import XCTest

/// Taps through the sample app: tabs, a chat, the keyboard, sending, going back.
/// `TEST_RUNNER_ZPTAH_SHOTS=<folder>` also saves a picture of each step.
final class NavigationTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
    }

    private func launch(_ arguments: String...) {
        app.launchArguments = ["-hideSampleTag", "YES"] + arguments
        app.launch()
    }

    private func shot(_ name: String) {
        guard let folder = ProcessInfo.processInfo.environment["ZPTAH_SHOTS"] else { return }
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: folder).appendingPathComponent("\(name).png"))
    }

    private func title(_ text: String) -> XCUIElement { app.staticTexts[text].firstMatch }

    func testTabsOpenTheirScreens() {
        launch()
        for (tab, row) in [("Sessions", "Working now"), ("Inbox", "Approvals"), ("Settings", "Vault"), ("Home", "Monos")] {
            app.buttons[tab].firstMatch.tap()
            let element = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", row)).firstMatch
            XCTAssertTrue(element.waitForExistence(timeout: 5), "\(tab) shows \(row)")
            XCTAssertTrue(element.isHittable, "\(tab) is in front")
        }
    }

    func testContentScrollsBehindTheBars() {
        launch("-screen", "sessions")
        XCTAssertTrue(app.buttons["Sessions"].waitForExistence(timeout: 5))
        app.swipeUp(velocity: .slow)
        shot("step-scrolled-sessions")
        // The bar stays where it is and still answers.
        app.buttons["Home"].firstMatch.tap()
        XCTAssertTrue(app.buttons["Home"].firstMatch.isSelected)
    }

    func testChatKeyboardSendAndBack() {
        launch()
        let pixel = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Pixel'")).firstMatch
        XCTAssertTrue(pixel.waitForExistence(timeout: 5))
        pixel.tap()
        let field = app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Send a follow-up'")).firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["Settings"].exists, "the tab bar is not on a chat")
        let resting = field.frame
        field.tap()
        let keyboard = app.keyboards.firstMatch
        XCTAssertTrue(keyboard.waitForExistence(timeout: 5))
        field.typeText("Thanks")
        XCTAssertLessThan(field.frame.maxY, keyboard.frame.minY, "the box is above the keyboard")
        XCTAssertLessThan(field.frame.minY, resting.minY)
        shot("step-keyboard")
        app.buttons["Send"].tap()
        XCTAssertTrue(app.staticTexts["You: Thanks"].waitForExistence(timeout: 5))
        shot("step-sent")
        app.buttons["Back"].tap()
        XCTAssertTrue(app.buttons["Settings"].waitForExistence(timeout: 5))
    }

    func testSwipeFromTheEdgeGoesBack() {
        launch("-screen", "chat")
        XCTAssertTrue(app.buttons["Back"].waitForExistence(timeout: 5))
        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5))
        edge.press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)))
        XCTAssertTrue(app.buttons["Settings"].waitForExistence(timeout: 5))
    }

    /// A payment can be denied here and never allowed.
    func testDenyInTheInbox() {
        launch("-screen", "inbox")
        let deny = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Deny'"))
        XCTAssertTrue(deny.firstMatch.waitForExistence(timeout: 5))
        let before = deny.count
        XCTAssertLessThan(app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Allow once'")).count, before)
        deny.firstMatch.tap()
        let fewer = XCTNSPredicateExpectation(predicate: NSPredicate(format: "count == %d", before - 1), object: deny)
        XCTAssertEqual(XCTWaiter.wait(for: [fewer], timeout: 5), .completed)
    }
}
