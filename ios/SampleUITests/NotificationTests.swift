import XCTest

/// Real iOS notifications of the sample app on the simulator's lock screen: the content extension draws the held one,
/// and its buttons come from the rules. Slow and dependent on how the system behaves, so it runs only when asked:
/// `TEST_RUNNER_ZPTAH_NOTIFICATIONS=1`; `TEST_RUNNER_ZPTAH_SHOTS=<folder>` also saves a picture of each screen.
final class NotificationScreenTests: XCTestCase {
    private var app: XCUIApplication!
    private let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")

    override func setUpWithError() throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["ZPTAH_NOTIFICATIONS"] == "1", "set TEST_RUNNER_ZPTAH_NOTIFICATIONS=1")
        continueAfterFailure = false
        app = XCUIApplication()
    }

    private func shot(_ name: String) {
        guard let folder = ProcessInfo.processInfo.environment["ZPTAH_SHOTS"] else { return }
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: URL(fileURLWithPath: folder).appendingPathComponent("\(name).png"))
    }

    private func launch(_ screen: String, after: Int = 4) {
        app.launchArguments = ["-hideSampleTag", "YES", "-screen", screen, "-after", String(after)]
        app.launch()
        let allow = springboard.buttons["Allow"]
        if allow.waitForExistence(timeout: 2) { allow.tap() }
    }

    private func pause(_ seconds: Double) { Thread.sleep(forTimeInterval: seconds) }

    /// Locks the phone and wakes it on the lock screen.
    private func lock() {
        XCUIDevice.shared.perform(NSSelectorFromString("pressLockButton"))
        pause(1)
        XCUIDevice.shared.press(.home)
    }

    private func onLockScreen(_ screen: String, waiting: Double = 12) {
        // Delivered only once the phone is locked: one that arrives before is filed away, not shown on the lock screen.
        launch(screen, after: 10)
        pause(1)
        lock()
        pause(waiting)
    }

    private func element(_ text: String) -> XCUIElement {
        springboard.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    private func hold(_ text: String) {
        let note = element(text)
        XCTAssertTrue(note.waitForExistence(timeout: 10), "a notification with \(text)")
        // A synthesized long press does not expand a notification on the lock screen; swiping it aside and
        // choosing View opens the same expanded view.
        note.swipeLeft()
        let view = springboard.buttons["View"].firstMatch
        XCTAssertTrue(view.waitForExistence(timeout: 5), "View, to expand the notification")
        view.tap()
        // The extension's first draw takes a moment; its words are the sign that it is there.
        let drawn = springboard.otherElements["notification-expanded-view"].staticTexts.firstMatch
        XCTAssertTrue(drawn.waitForExistence(timeout: 20), "the expanded view")
        pause(2)
    }

    private func button(_ name: String) -> Bool { springboard.buttons[name].firstMatch.exists }

    override func tearDown() {
        // Unlocked again for the next one.
        XCUIDevice.shared.press(.home)
        pause(0.5)
        XCUIDevice.shared.press(.home)
        app?.terminate()
    }

    func testLockScreens() {
        for screen in ["s223", "s224", "s232", "s243", "s247", "s250"] {
            onLockScreen(screen)
            shot(screen)
            tearDown()
        }
    }

    /// S245: with "Show Previews" off, iOS shows only the placeholder of the category.
    func testHiddenPreviewsShowNoContent() {
        // Settings has a page for the app only once it has asked to notify.
        launch("s245", after: 600)
        app.terminate()
        showPreviews("Never")
        addTeardownBlock { @MainActor in self.showPreviews("Always") }
        onLockScreen("s245")
        shot("s245")
        XCTAssertTrue(element("A request waits for you").waitForExistence(timeout: 10))
        XCTAssertFalse(element("src/auth").exists)
        XCTAssertFalse(element("Fix flaky login test").exists)
    }

    private func showPreviews(_ choice: String) {
        let settings = XCUIApplication(bundleIdentifier: "com.apple.Preferences")
        settings.terminate()
        settings.launch()
        // Settings may open where it was left, so each step is taken only if it is there.
        for name in ["Apps", "zptah sample", "Notifications", "Show Previews"] {
            let row = settings.staticTexts[name].firstMatch
            for _ in 0..<10 where !row.waitForExistence(timeout: 3) { settings.swipeUp() }
            if row.exists { row.tap() }
        }
        let row = settings.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", choice)).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10), choice)
        row.tap()
        pause(1)
        settings.terminate()
    }

    func testBannerOverTheHomeScreen() {
        launch("s233", after: 8)
        XCUIDevice.shared.press(.home)
        XCTAssertTrue(element("Low risk").waitForExistence(timeout: 20))
        pause(0.7)
        shot("s233")
    }

    func testTheLowRiskRequestOffersAllow() {
        onLockScreen("s235")
        hold("Low risk")
        shot("s235")
        XCTAssertTrue(button("Allow once"))
        XCTAssertTrue(button("Deny"))
        XCTAssertTrue(button("Open"))
    }

    func testHighRiskOffersNoAllow() {
        onLockScreen("s236")
        hold("High risk")
        shot("s236")
        XCTAssertFalse(button("Allow once"))
        XCTAssertTrue(button("Deny"))
    }

    func testAPaymentOffersNoAllow() {
        onLockScreen("s237")
        hold("Payment")
        shot("s237")
        XCTAssertFalse(button("Allow once"))
        XCTAssertTrue(button("Deny payment"))
    }

    func testAQuestionOffersItsChoicesAndTakesText() {
        onLockScreen("s238")
        hold("Which login flow")
        shot("s238")
        XCTAssertTrue(button("Passkey"))
        let own = springboard.buttons["Write your own answer"].firstMatch
        XCTAssertTrue(own.exists)
        own.tap()
        pause(1.5)
        springboard.typeText("Email first, passkey later")
        pause(0.5)
        shot("s239")
    }

    func testAFinishedSessionTakesAReply() {
        onLockScreen("s240")
        hold("Write release notes")
        shot("s240")
        let reply = springboard.buttons["Reply"].firstMatch
        XCTAssertTrue(reply.exists)
        reply.tap()
        pause(1.5)
        springboard.typeText("Add the date picker too")
        pause(0.5)
        shot("s241")
    }

    func testFailedAnsweredAndOffline() {
        for (screen, text) in [("s242", "Import old orders"), ("s248", "Not sent"), ("s249", "Already answered")] {
            onLockScreen(screen)
            hold(text)
            shot(screen)
            XCTAssertEqual(button("Try again"), screen == "s248", screen)
            XCTAssertFalse(button("Allow once"), screen)
            tearDown()
        }
    }

    func testTheGroupOpens() {
        onLockScreen("s244")
        let top = element("High risk")
        XCTAssertTrue(top.waitForExistence(timeout: 10))
        top.tap()
        pause(2)
        shot("s244")
    }

    func testASignedOutPhoneShowsNoContent() {
        onLockScreen("signedOut")
        hold("Low risk")
        shot("extra-signed-out-held")
        XCTAssertFalse(button("Allow once"))
        XCTAssertFalse(button("Deny"))
        // Only the held view is ours. The alert under it is what was sent, drawn by iOS; the server must stop
        // sending to a signed-out phone.
        let held = springboard.otherElements["notification-expanded-view"]
        XCTAssertTrue(held.staticTexts["Signed out"].exists)
        XCTAssertFalse(held.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", "src/auth/session.ts")).firstMatch.exists)
    }

    /// The button goes through the content extension to the app, which answers and says so.
    func testAllowFromTheHeldNotificationIsCarriedOut() {
        onLockScreen("s246")
        hold("Low risk")
        let allow = springboard.buttons["Allow once"].firstMatch
        XCTAssertTrue(allow.exists)
        // What iOS draws to unlock (Face ID) needs an enrolled phone; the picture is of the held request it sits over.
        shot("s246")
        allow.tap()
        pause(2)
        shot("extra-after-allow")
        // The lock screen does not put the replaced notification into its accessibility tree, so the sample app says
        // what the forwarded button came to. The picture above shows the notification itself.
        app.activate()
        let outcome = app.staticTexts["action-outcome"]
        XCTAssertTrue(outcome.waitForExistence(timeout: 10), "the button reached the app")
        XCTAssertEqual(outcome.label, "Action: Allowed once")
    }

    func testLiveActivitiesOnTheLockScreen() {
        for screen in ["s273", "s274", "s275", "s276", "s273hidden"] {
            launch(screen)
            pause(3)
            lock()
            pause(3)
            // The first time, iOS asks under the card whether to keep them.
            let answers = springboard.buttons.matching(NSPredicate(format: "label IN %@", ["Allow", "Always Allow"]))
            if answers.firstMatch.waitForExistence(timeout: 2) { answers.firstMatch.tap(); pause(1) }
            shot(screen)
            tearDown()
        }
    }

    func testTheDynamicIsland() {
        for screen in ["s278", "s279", "s280", "s281"] {
            launch(screen)
            pause(3)
            XCUIDevice.shared.press(.home)
            pause(2)
            shot("extra-compact-\(screen)")
            springboard.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.03)).press(forDuration: 1.5)
            pause(1.5)
            shot(screen)
            tearDown()
        }
    }

    func testPagesOfTheApp() {
        for screen in ["s225", "s226", "s227", "s234", "s277"] {
            launch(screen)
            pause(3)
            shot(screen)
            app.terminate()
        }
    }
}
