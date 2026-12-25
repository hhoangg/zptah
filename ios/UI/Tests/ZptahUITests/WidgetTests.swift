import XCTest
@testable import ZptahSampleData
@testable import ZptahGroup
@testable import ZptahUI

/// The rules of the widgets (5.4).
@MainActor
final class WidgetTests: XCTestCase {
    private let now = SampleBackend.now

    private func face(_ computer: WidgetComputer?, options: WidgetOptions = WidgetOptions(), chosen: String? = nil, concealed: Bool = false) -> WidgetFace {
        .of(state: computer.map(SampleWidgets.state), options: options, computer: chosen, now: now, concealed: concealed)
    }

    private func json<T: Encodable>(_ value: T) throws -> String { String(decoding: try JSONEncoder().encode(value), as: UTF8.self) }

    func testWithNoStateItIsSignedOut() {
        XCTAssertEqual(face(nil), .signedOut)
        XCTAssertEqual(WidgetFace.of(state: WidgetState(), options: WidgetOptions(), computer: nil, now: now, concealed: false), .noComputer)
    }

    func testNothingReadAndNothingChosenAreSaid() {
        let paired = [WidgetPaired(id: "studio", name: "Studio Mac")]
        XCTAssertEqual(WidgetFace.of(state: WidgetState(paired: paired), options: WidgetOptions(), computer: nil, now: now, concealed: false), .notRead)
        XCTAssertEqual(WidgetFace.of(state: WidgetState(paired: paired), options: WidgetOptions(hiddenComputers: ["studio"]), computer: nil, now: now, concealed: false), .nothingChosen)
    }

    func testAWidgetSetToOneComputerNeverShowsAnother() {
        XCTAssertEqual(face(SampleWidgets.computer(), chosen: "build"), .notRead)
        // One that is not paired any more is not waited for.
        guard case .shown(let shown) = face(SampleWidgets.computer(), chosen: "gone") else { return XCTFail("nothing shown") }
        XCTAssertEqual(shown.computer.id, "studio")
    }

    func testOldDataIsNeverCurrent() {
        XCTAssertEqual(WidgetFace.freshness(of: SampleWidgets.computer(read: 14), now: now), .current)
        XCTAssertEqual(WidgetFace.freshness(of: SampleWidgets.computer(read: 15), now: now), .old(15))
        XCTAssertEqual(WidgetFace.freshness(of: SampleWidgets.computer(online: false), now: now), .offline)
    }

    func testTheTimelineRedrawsWhenTheDataGetsOld() {
        let computer = SampleWidgets.computer(read: 3)
        let dates = WidgetFace.timeline(state: SampleWidgets.state(computer), now: now)
        XCTAssertEqual(dates.first, now)
        XCTAssertTrue(dates.contains(computer.savedAt.addingTimeInterval(WidgetFace.oldAfter)))
        XCTAssertEqual(dates, dates.sorted())
    }

    func testConcealedShowsCountsAndNoName() {
        guard case .counts(let counts) = face(SampleWidgets.computer(), concealed: true) else { return XCTFail("names shown") }
        XCTAssertEqual(counts.running, 2)
        XCTAssertEqual(counts.waiting, 3)
        XCTAssertTrue(counts.locked)
    }

    func testTheSettingsSayWhatNotificationsFollow() {
        XCTAssertTrue(WidgetSettingsScreen.privacyNote.contains("Notifications follow Show Previews in iOS Settings."))
    }

    func testWithNamesOffNoNameIsKeptAtAll() throws {
        let options = WidgetOptions(namesAndText: false)
        let computer = SampleWidgets.computer()
        let state = WidgetStore.merged(nil, paired: SampleWidgets.state(computer).paired, reading: computer, offline: nil, options: options)
        let text = try json(state)
        for name in ["Fix flaky login test", "Push to main", "Which login flow", "storefront", "Pixel", "Studio Mac", "build-box"] {
            XCTAssertFalse(text.contains(name), name)
        }
        guard case .counts(let counts) = WidgetFace.of(state: state, options: options, computer: nil, now: now, concealed: false) else { return XCTFail("names shown") }
        XCTAssertEqual(counts.waiting, 3)
        XCTAssertEqual(counts.running, 2)
        XCTAssertFalse(counts.locked)
    }

    /// Signing out wipes the folder; what the person turned off stays off.
    func testThePrivacySwitchesSurviveASignOut() throws {
        let suite = "widget-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let folder = SharedFolder(url: FileManager.default.temporaryDirectory.appendingPathComponent(suite, isDirectory: true))
        defer { folder.wipe() }
        let shared = SharedState(defaults: defaults)
        let store = WidgetStore(folder: folder, shared: shared)
        try store.save(WidgetOptions(namesAndText: false, hiddenComputers: ["studio"]))
        folder.wipe()
        shared.clear()
        XCTAssertFalse(store.options().namesAndText)
        XCTAssertEqual(store.options().hiddenComputers, ["studio"])
    }

    func testAComputerTurnedOffOrUnpairedLeavesTheState() throws {
        let computer = SampleWidgets.computer()
        let paired = SampleWidgets.state(computer).paired
        let old = SampleWidgets.state(computer)
        let off = WidgetStore.merged(old, paired: paired, reading: computer, offline: nil, options: WidgetOptions(hiddenComputers: ["studio"]))
        XCTAssertTrue(off.computers.isEmpty)
        XCTAssertFalse(try json(off).contains("Fix flaky"))
        let gone = WidgetStore.merged(old, paired: [paired[1]], reading: nil, offline: nil, options: WidgetOptions())
        XCTAssertTrue(gone.computers.isEmpty)
    }

    func testAComputerThatLeftIsMarkedAndKeepsItsTime() {
        let computer = SampleWidgets.computer(read: 2)
        let state = WidgetStore.merged(SampleWidgets.state(computer), paired: SampleWidgets.state(computer).paired, reading: nil, offline: "studio", options: WidgetOptions())
        XCTAssertEqual(state.computers.first?.online, false)
        XCTAssertEqual(state.computers.first?.savedAt, computer.savedAt)
    }

    func testEveryTapOnlyOpensAPageOfTheApp() {
        let faces: [WidgetFace] = [face(nil), .noComputer, .nothingChosen, .notRead, face(SampleWidgets.computer()), face(SampleWidgets.computer(empty: true)), face(SampleWidgets.computer(), concealed: true)]
        for subject in WidgetSubject.allCases {
            for face in faces {
                let url = ZptahWidgetView.url(subject: subject, face: face)
                XCTAssertEqual(url.scheme, "zptah")
                XCTAssertTrue(["home", "inbox", "sessions", "new-session", "widget-settings", "pair", "mono"].contains(url.host ?? ""), url.absoluteString)
            }
        }
    }

    func testTheChosenMonosComeInTheirOrder() {
        let computer = SampleWidgets.computer()
        XCTAssertEqual(ZptahWidgetView.chosen(computer, ["sample-atlas", "gone", "sample-pixel"]).map(\.name), ["Atlas", "Pixel"])
        XCTAssertEqual(ZptahWidgetView.chosen(computer, []).map(\.name), ["Pixel", "Relay", "Atlas", "Scout"])
    }

    func testAges() {
        XCTAssertEqual(ZptahWidgetView.age(now, now: now), "1m")
        XCTAssertEqual(ZptahWidgetView.age(now.addingTimeInterval(-7200), now: now), "2h")
        XCTAssertEqual(ZptahWidgetView.age(now.addingTimeInterval(-200_000), now: now), "2d")
    }
}
