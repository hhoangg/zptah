import XCTest
@testable import ZptahUI
@testable import ZptahWire

final class SessionTests: XCTestCase {
    func testStartSendsOnlyWhatWasChosen() {
        var draft = NewSessionDraft(projectId: "p")
        draft.text = "Do it"
        XCTAssertEqual(Set(Wire.startParams(draft).keys), ["projectId", "text"])
        draft.workspace = .newWorktree
        draft.access = "full-access"
        XCTAssertEqual(Wire.startParams(draft)["workspaceMode"] as? String, "worktree")
        XCTAssertNil(Wire.startParams(draft)["runtimeMode"], "a phone never starts with full access")
    }

    func testCloudStartLeavesOutTheWorkspaceAndUnsetKeys() {
        var draft = NewSessionDraft(projectId: "p")
        draft.workspace = .newWorktree
        draft.cloud = CloudTarget(kind: "sandbox", size: "medium")
        let params = Wire.startParams(draft)
        XCTAssertNil(params["workspaceMode"])
        XCTAssertEqual(Set((params["target"] as? [String: Any] ?? [:]).keys), ["kind", "size"])
    }

    func testOnlyKnownCloudKindsAreOffered() {
        let cloud = Wire.cloudOptions(["backends": [["kind": "sandbox", "ready": true], ["kind": "other", "ready": true]]])
        XCTAssertEqual(cloud.kinds.map(\.id), ["sandbox"])
    }

    func testAPageCountsWhatTheComputerSent() {
        let page = Wire.sessionPage(["sessions": [["id": "a", "projectId": "p"], ["id": "b", "projectId": "p", "monoId": "m"]], "hasMore": true], project: .init(id: "p", name: "web"))
        XCTAssertEqual(page.sessions.map(\.id), ["a"])
        XCTAssertEqual(page.sessions.first?.project, "web")
        XCTAssertEqual(page.count, 2)
        XCTAssertTrue(page.hasMore)
    }

    func testHiddenAgentsLeaveTheList() {
        var session = SessionSummary(id: "a", title: "A", project: "web", place: "", status: .idle, at: .now)
        session.agent = "cursor"
        XCTAssertFalse(SessionFilter(hiddenAgents: ["cursor"]).keeps(session))
        XCTAssertTrue(SessionFilter(hiddenAgents: ["codex"]).keeps(session))
    }
}
