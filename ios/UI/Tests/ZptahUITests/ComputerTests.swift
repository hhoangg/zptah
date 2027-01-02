import XCTest
@testable import ZptahSampleData
@testable import ZptahUI
@testable import ZptahWire

final class ComputerTests: XCTestCase {
    func testHealthAddsUpTheProcessesOfASession() {
        let health = Wire.health([
            "cpuPercent": NSNull(), "memory": ["usedBytes": 3, "totalBytes": 4], "load": NSNull(),
            "highUsage": ["active": false, "reasons": ["memory"]],
            "processes": [
                ["sessionId": "a", "name": "node", "memoryBytes": 1], ["sessionId": "b", "name": "cargo", "memoryBytes": 5],
                ["sessionId": "a", "name": "node", "memoryBytes": 2],
            ],
        ], titles: ["a": "Fix it"], responseMs: 12)
        XCTAssertNil(health.cpuPercent)
        XCTAssertNil(health.cores, "the computer does not send how many")
        XCTAssertEqual(health.memoryPercent, 75)
        XCTAssertEqual(health.reasons, [], "no warning unless the computer says it stayed high")
        XCTAssertEqual(health.processes.map(\.title), ["A session", "Fix it"])
        XCTAssertEqual(health.processes.last?.note, "2 processes · node")
        XCTAssertEqual(health.processes.last?.bytes, 3)
    }

    func testPeersNameTheOtherEndAndLeaveOutRevoked() {
        func peer(_ id: String, role: String, state: String) -> [String: Any] {
            ["peerId": id, "role": role, "primaryDesktopId": "p", "primaryName": "Primary", "executorDesktopId": "e", "executorName": "Executor", "state": state, "permission": NSNull()]
        }
        let now = Date()
        let peers = Wire.peers(
            [peer("1", role: "primary", state: "confirmed"), peer("2", role: "executor", state: "pending"), peer("3", role: "primary", state: "revoked")],
            machines: [["id": "e", "snapshotAgeMs": 60_000, "monos": [["monoId": "m", "name": "Ledger", "status": "idle"]]]], now: now
        )
        XCTAssertEqual(peers.map(\.name), ["Executor", "Primary"])
        XCTAssertEqual(peers.map(\.canCommand), [false, false])
        XCTAssertEqual(peers[0].monos.map(\.name), ["Ledger"])
        XCTAssertNotNil(peers[0].asOf)
        XCTAssertNil(peers[1].asOf)
    }

    func testAnUnknownComputerColourIsDerivedNotUsed() {
        let derived = ComputerLook.shownColor("url(x)", id: "desktop")
        XCTAssertTrue(ComputerLook.colors.contains { $0.value == derived })
        XCTAssertEqual(ComputerLook.shownColor("#459CF7", id: "desktop"), "#459cf7")
        XCTAssertEqual(ComputerLook.initials("Studio Mac"), "SM")
        XCTAssertEqual(ComputerLook.initials("  "), "?")
    }

    @MainActor func testSearchFindsNamesAndSettingsPages() {
        let store = SampleBackend(delay: .zero).store
        func search(_ query: String, _ scope: SearchResults.Scope = .all) -> SearchResults {
            SearchResults(query, scope: scope, monos: store.monos, sessions: store.sessions, projects: store.projectList)
        }
        XCTAssertTrue(search("  ").isEmpty)
        XCTAssertEqual(search("LOGIN").sessions.map(\.title), ["Fix flaky login test"])
        XCTAssertEqual(search("login").pages.map(\.search), ["Security"])
        XCTAssertEqual(search("store", .projects).projects.map(\.name), ["storefront"])
        XCTAssertTrue(search("login", .monos).sessions.isEmpty)
    }

    @MainActor func testSavedDataOffersNothingToAnswer() {
        let backend = SampleBackend(delay: .zero)
        XCTAssertTrue(backend.store.canAnswerNow)
        for status in [Computer.Status.connecting, .noRelay, .offline, .reconnecting] {
            backend.store.computer.status = status
            XCTAssertFalse(backend.store.canAnswerNow)
        }
    }
}
