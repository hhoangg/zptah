import XCTest
@testable import ZptahSampleData
@testable import ZptahUI

/// The rules of the computer settings pages (part 4.7). Every secret here is fake and put together at run time.
@MainActor
final class ComputerSettingsTests: XCTestCase {
    private let diagnostics = BugReport.Diagnostics(app: "zptah for phones 0.4.0", desktop: "0.57.1, macOS", link: "connected",
                                                    errors: ["9:38 changes.list timed out"])

    func testAReportLosesSecretsEmailsAndHomeFolders() {
        let fake = "gh" + "p_" + String(repeating: "x", count: 20)
        let lines = [
            "clone https://someone:hunter2@git.example/repo",
            "Authorization: Bearer abc.def-ghi",
            "{\"api_key\": \"value-one\"}",
            "DEPLOY_TOKEN=value-two",
            "https://example.test/cb?code=value-three&x=1",
            "token \(fake)",
            "mail person@example.test",
            "/Users/somebody/Code/app and /home/other/app",
        ]
        let clean = BugReport.redact(lines.joined(separator: "\n"))
        for secret in ["hunter2", "abc.def", "value-one", "value-two", "value-three", fake, "person@", "somebody", "/home/other"] {
            XCTAssertFalse(clean.contains(secret), secret)
        }
        XCTAssertTrue(clean.contains("~/Code/app"))
        XCTAssertTrue(clean.contains("&x=1"))
    }

    func testRecentErrorsGoOnlyWhenAskedFor() {
        var report = BugReport(what: "The list stayed empty.", diagnostics: diagnostics, includesErrors: true)
        XCTAssertTrue(report.text.contains("changes.list timed out"))
        report.includesErrors = false
        XCTAssertFalse(report.text.contains("changes.list"))
        XCTAssertFalse(report.issueURL!.absoluteString.contains("changes.list"))
    }

    func testAnIssueAddressStaysShortAndOnThePublicRepository() {
        let long = String(repeating: "word & other words ", count: 2000)
        let url = BugReport(what: long, diagnostics: diagnostics, includesErrors: true).issueURL!
        XCTAssertLessThanOrEqual(url.absoluteString.count, BugReport.longestURL)
        XCTAssertEqual(url.host, "github.com")
        XCTAssertEqual(url.path, "/hhoangg/zptah/issues/new")
    }

    func testADefaultNeverPresetsFullAccessOrWhatTheComputerNoLongerOffers() {
        let catalog = Samples.catalog(access: "supervised")
        var draft = NewSessionDraft(projectId: "p")
        draft.harness = "claude"
        draft.model = "sonnet"
        draft.access = "supervised"

        var choice = SessionDefault(model: "gone", harness: "claude", access: "full-access")
        choice.apply(to: &draft, catalog: catalog)
        XCTAssertEqual(draft.model, "sonnet")
        XCTAssertEqual(draft.access, "supervised")

        choice = SessionDefault(model: "opus", harness: "claude", effort: "low", access: "auto")
        choice.apply(to: &draft, catalog: catalog)
        XCTAssertEqual(draft.model, "opus")
        XCTAssertEqual(draft.settings["effort"], "low")
        XCTAssertEqual(draft.access, "auto")
    }

    func testADefaultIsKeptPerComputerAndCleared() {
        SessionDefault.clear()
        SessionDefault.write(SessionDefault(model: "opus", harness: "claude"), for: "one")
        XCTAssertEqual(SessionDefault.read("one").model, "opus")
        XCTAssertNil(SessionDefault.read("two").model)
        SessionDefault.clear()
        XCTAssertNil(SessionDefault.read("one").model)
    }

    func testARefusedListSaysWhyByWhatThePhoneMayDo() {
        let refused = SendRefused(code: "forbidden")
        XCTAssertEqual(SelectionNotice.of(refused, canControl: true), .denied)
        XCTAssertEqual(SelectionNotice.of(refused, canControl: false), .needsControl)
        XCTAssertEqual(SelectionNotice.of(SendRefused(code: "desktop_offline"), canControl: true), .offline)
        XCTAssertNil(SelectionNotice.of(SendRefused(code: "other"), canControl: true))
    }

    func testASecondTapWhileAChangeRunsDoesNothing() async {
        let store = SampleBackend().store
        let state = store.computerSettings
        var runs = 0
        store.computerChange { _ in
            runs += 1
            try? await Task.sleep(for: .milliseconds(50))
        }
        store.computerChange { _ in runs += 1 }
        while state.busy { try? await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(runs, 1)
        XCTAssertEqual(state.revision, 1)
    }
}
