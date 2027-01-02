import XCTest
@testable import ZptahUI

final class ApprovalPolicyTests: XCTestCase {
    private func request(_ kind: ApprovalRequest.Kind, _ risk: ApprovalRequest.Risk?, desktopOnly: Bool = false, canRemember: Bool = true) -> ApprovalRequest {
        ApprovalRequest(id: "1", chat: ChatRef(.mono, id: "m", title: "Pixel"), asker: "Pixel", kind: kind, risk: risk, title: "t", summary: "s", detail: "d", desktopOnly: desktopOnly, canRemember: canRemember, at: nil)
    }

    private func answers(_ request: ApprovalRequest, canControl: Bool = true, always: Bool = true) -> [ApprovalPolicy.Answer] {
        ApprovalPolicy.answers(for: request, canControl: canControl, supportsAlwaysAllow: always)
    }

    func testPaymentsAndSavedPasswordsCanOnlyBeDenied() {
        for kind in [ApprovalRequest.Kind.payment, .savedPassword] {
            for risk in [ApprovalRequest.Risk.low, .medium, .high, nil] { XCTAssertEqual(answers(request(kind, risk)), [.deny]) }
        }
    }

    func testAlwaysAllowIsTheComputersOfferNotTheRiskLevel() {
        for risk in [ApprovalRequest.Risk.low, .medium, .high, nil] {
            XCTAssertEqual(answers(request(.editFiles, risk)), [.deny, .allowOnce, .allowForSession])
            // A low level alone offers nothing.
            XCTAssertEqual(answers(request(.editFiles, risk, canRemember: false)), [.deny, .allowOnce])
        }
        XCTAssertEqual(answers(request(.editFiles, .low), always: false), [.deny, .allowOnce])
        for other in [request(.command, .low), request(.unknown, .low)] {
            XCTAssertEqual(answers(other), [.deny, .allowOnce])
        }
    }

    func testDesktopOnlyRequestsCanOnlyBeDenied() {
        XCTAssertEqual(answers(request(.editFiles, .low, desktopOnly: true)), [.deny])
        XCTAssertNotNil(ApprovalPolicy.note(for: request(.command, .low, desktopOnly: true), canControl: true))
    }

    func testReadOnlyPhoneAnswersNothing() {
        XCTAssertEqual(answers(request(.editFiles, .low), canControl: false), [])
        XCTAssertEqual(answers(request(.payment, .low), canControl: false), [])
    }

    func testNotificationAllowNeedsAKnownLowRisk() {
        XCTAssertTrue(ApprovalPolicy.canAllowFromNotification(request(.command, .low), canControl: true))
        for other in [request(.command, .medium), request(.command, .high), request(.command, nil), request(.payment, .low), request(.editFiles, .low, desktopOnly: true)] {
            XCTAssertFalse(ApprovalPolicy.canAllowFromNotification(other, canControl: true))
        }
        XCTAssertFalse(ApprovalPolicy.canAllowFromNotification(request(.command, .low), canControl: false))
    }
}

final class FormatTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private func before(_ seconds: Double) -> Date { now.addingTimeInterval(-seconds) }

    func testAges() {
        XCTAssertEqual(Format.age(before(0), now: now), "now")
        XCTAssertEqual(Format.age(before(59), now: now), "now")
        XCTAssertEqual(Format.age(before(60), now: now), "1m")
        XCTAssertEqual(Format.age(before(3599), now: now), "59m")
        XCTAssertEqual(Format.age(before(3600), now: now), "1h")
        XCTAssertEqual(Format.age(before(86_400), now: now), "1d")
        XCTAssertEqual(Format.age(before(-30), now: now), "now", "a computer clock ahead of the phone")
        XCTAssertEqual(Format.ago(before(0), now: now), "just now")
        XCTAssertEqual(Format.ago(before(180), now: now), "3 min ago")
    }

    func testBadge() {
        XCTAssertNil(Format.badge(0))
        XCTAssertEqual(Format.badge(3), "3")
        XCTAssertEqual(Format.badge(99), "99")
        XCTAssertEqual(Format.badge(100), "99+")
    }

    func testNeedsYou() {
        XCTAssertEqual(Format.needsYou(1), "1 thing needs you")
        XCTAssertEqual(Format.needsYou(3), "3 things need you")
    }

    func testElapsedReadsLikeTheWeb() {
        XCTAssertEqual(Format.elapsed(milliseconds: 400), "1s")
        XCTAssertEqual(Format.elapsed(milliseconds: 59_000), "59s")
        XCTAssertEqual(Format.elapsed(milliseconds: 120_000), "2m")
        XCTAssertEqual(Format.elapsed(milliseconds: 124_000), "2m 4s")
    }
}

final class SessionListTests: XCTestCase {
    private var calendar: Calendar { var c = Calendar(identifier: .gregorian); c.timeZone = TimeZone(identifier: "UTC")!; return c }
    private let now = Date(timeIntervalSince1970: 1_800_000_000) // 08:00 UTC

    private func session(_ id: String, _ status: SessionSummary.Status = .done, hours: Double = 1, project: String = "a") -> SessionSummary {
        SessionSummary(id: id, title: id, project: project, place: "main", status: status, at: now.addingTimeInterval(-hours * 3600))
    }

    private func ids(_ sessions: [SessionSummary], folders: [SessionFolder] = [], filter: SessionFilter = .init()) -> [String: [String]] {
        Dictionary(uniqueKeysWithValues: SessionList.sections(sessions, folders: folders, filter: filter, now: now, calendar: calendar).map { ($0.id, $0.sessions.map(\.id)) })
    }

    func testEverySessionShowsOnceAndWaitingComesFirst() {
        let folder = SessionFolder(id: "f", name: "Folder", sessionIds: ["waits", "inFolder"])
        let sections = SessionList.sections([session("inFolder"), session("today", hours: 2), session("waits", .needsYou), session("old", hours: 90), session("yesterday", hours: 20)], folders: [folder], filter: .init(), now: now, calendar: calendar)
        XCTAssertEqual(sections.map(\.id), ["needs-you", "folder:f", "today", "yesterday", "earlier"])
        XCTAssertEqual(sections.flatMap { $0.sessions.map(\.id) }, ["waits", "inFolder", "today", "yesterday", "old"])
        XCTAssertEqual(sections[1].title, "Folder")
        XCTAssertEqual(sections[1].suffix, "· folder")
        XCTAssertEqual(sections[1].count, "1 session")
    }

    func testNewestFirst() { XCTAssertEqual(ids([session("b", hours: 3), session("a", hours: 1)])["today"], ["a", "b"]) }

    func testFilters() {
        let all = [session("a1", .working), session("a2"), session("b1", .working, project: "b")]
        XCTAssertEqual(ids(all, filter: .init(workingOnly: true)), ["today": ["a1", "b1"]])
        XCTAssertEqual(ids(all, filter: .init(project: "a")), ["today": ["a1", "a2"]])
        XCTAssertEqual(ids(all, filter: .init(project: "b", workingOnly: true)), ["today": ["b1"]])
        XCTAssertEqual(ids(all, filter: .init(project: "c")), [:])
    }

    func testAnEmptyFolderIsNotShown() {
        XCTAssertNil(ids([session("x")], folders: [SessionFolder(id: "f", name: "F", sessionIds: ["gone"])])["folder:f"])
    }
}

final class QuestionTests: XCTestCase {
    private func question(several: Bool) -> QuestionRequest.Question {
        .init(id: "q", prompt: "?", options: [.init(id: "1", label: "1"), .init(id: "2", label: "2")], allowsSeveral: several, allowsOwnAnswer: true)
    }

    func testSingleChoiceReplacesAndSeveralAdd() {
        let one = QuestionCard.toggling("1", in: question(several: false), .init())
        XCTAssertEqual(QuestionCard.toggling("2", in: question(several: false), one).choices, ["q": ["2"]])
        XCTAssertEqual(QuestionCard.toggling("2", in: question(several: true), one).choices, ["q": ["1", "2"]])
        XCTAssertEqual(QuestionCard.toggling("1", in: question(several: true), one).choices, ["q": []])
    }

    func testAnsweredNeedsAChoiceOrWords() {
        XCTAssertFalse(QuestionCard.isAnswered(question(several: false), .init()))
        XCTAssertFalse(QuestionCard.isAnswered(question(several: false), .init(own: ["q": "  "])))
        XCTAssertTrue(QuestionCard.isAnswered(question(several: false), .init(own: ["q": "both"])))
        XCTAssertEqual(QuestionCard.trimmed(.init(choices: ["q": []], own: ["q": " both\n"])), .init(own: ["q": "both"]))
    }
}
