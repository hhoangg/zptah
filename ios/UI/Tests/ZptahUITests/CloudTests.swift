import XCTest
@testable import ZptahSampleData
@testable import ZptahUI
@testable import ZptahWire

/// The rules of the cloud (part 4.6). Every name is made up.
@MainActor
final class CloudTests: XCTestCase {
    func testAPriceShowsOnlyWhenTheComputerSendsOne() {
        let list = Wire.cloudList(["instances": [
            ["kind": "sandbox", "instance": "a", "displayName": "one", "state": "available", "costEstimatePerHour": 0.36],
            ["kind": "codespace", "instance": "b", "state": "something-new", "stopReport": "stopping"],
            ["instance": "no-kind"],
        ], "otherCount": 2])
        XCTAssertEqual(list.instances.map(\.price), ["About $0.36/hour", nil])
        XCTAssertEqual(list.instances.map(\.state), [.available, .unknown])
        XCTAssertEqual(list.instances.map(\.stopReport), [nil, .stopping])
        XCTAssertEqual(list.others, 2)
    }

    func testAWatchFieldKeepsOnlyKnownStepsAndKinds() {
        XCTAssertNil(Wire.sessionCloud(["kind": "remote", "state": "available"]))
        let cloud = Wire.sessionCloud(["kind": "sandbox", "state": "starting", "startup": ["steps": [
            ["id": "create", "status": "done", "startedAt": 0.0, "finishedAt": 8000.0],
            ["id": "provision", "status": "skipped"],
            ["id": "invented", "status": "running"],
        ]], "move": ["step": "workspace", "status": "failed"]])!
        XCTAssertEqual(cloud.startup.map(\.id), ["create"])
        XCTAssertEqual(cloud.startup.first?.time, "8s")
        XCTAssertEqual(cloud.move.map(\.status).prefix(4), [.done, .done, .failed, .waiting])
        XCTAssertTrue(cloud.moveFailed)
        XCTAssertEqual(cloud.moveStep, 3)
    }

    func testTheSettingsChangeSendsOnlyWhatTheComputerAccepts() {
        XCTAssertEqual(Set(Wire.cloudChange(.copySetup(true, acknowledge: false)).keys), ["copyClaudeSetup"])
        XCTAssertEqual(Set(Wire.cloudChange(.copySetup(true, acknowledge: true)).keys), ["copyClaudeSetup", "acknowledgeNotice"])
        XCTAssertEqual(Set(Wire.cloudChange(.copyInstructions(false)).keys), ["copyInstructions"])
        let change = Wire.cloudChange(.project(.init(id: "p", name: "notes", backend: "codespace"),
                                               from: .init(id: "p", name: "notes", backend: "sandbox", machine: "small", account: "team")))
        XCTAssertEqual(Set(change.keys), ["projectId", "defaultBackend", "dockerAccount", "codespace"])
        XCTAssertTrue(change["dockerAccount"] is NSNull)
        XCTAssertTrue((change["codespace"] as? [String: Any])?["machine"] is NSNull)
    }

    func testARemovalPlanNamesWhatItTouches() {
        let plan = Wire.removalPlan(["planId": "1", "accountId": "team", "dockerId": "demo-team", "projects": ["p1", "p2"],
                                     "live": [["name": "box", "state": "running"]], "unchecked": [String](), "checkError": NSNull()], names: ["p1": "notes"])
        XCTAssertEqual(plan?.projects, ["notes", "p2"])
        XCTAssertEqual(plan?.live, ["box"])
        XCTAssertNil(plan?.warning)
        XCTAssertNil(Wire.removalPlan(["accountId": "team"], names: [:]))
    }

    func testAMoveRefusalIsNeverGuessed() {
        XCTAssertEqual(MoveRefusal.of("session_busy"), .turnRunning)
        XCTAssertEqual(MoveRefusal.of("disabled"), .off)
        XCTAssertNil(MoveRefusal.of("timeout"))
    }

    func testASecondTapWhileACloudChangeRunsDoesNothing() async throws {
        let store = SampleBackend(delay: .zero).store
        var calls = 0
        let slow: (any CloudBackend) async throws -> Void = { _ in
            calls += 1
            try await Task.sleep(for: .milliseconds(30))
        }
        store.cloudChange(slow)
        store.cloudChange(slow)
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(calls, 1)
        XCTAssertFalse(store.cloud.busy)
    }

    func testAPhoneThatCanOnlyReadStartsNothing() async throws {
        let store = SampleBackend(.readOnly, delay: .zero).store
        var calls = 0
        store.cloudChange { _ in calls += 1 }
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(calls, 0)
    }
}
