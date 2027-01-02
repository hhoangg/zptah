import XCTest
@testable import ZptahSampleData
@testable import ZptahUI
@testable import ZptahWire

/// The findings of the review of Cloud, Terminal, computer settings and Account. Every name is made up.
@MainActor
final class CloudReviewTests: XCTestCase {
    /// A clock the test moves: every look at it is `step` later than the one before.
    private func ticking(_ store: AppStore, step: TimeInterval) {
        var now = SampleBackend.now
        store.clock = {
            now += step
            return now
        }
        store.cloud.pollEvery = .milliseconds(1)
    }

    private func wait(_ what: String, _ done: () -> Bool) async {
        let end = Date().addingTimeInterval(10)
        while !done() {
            if Date() > end { return XCTFail("never: \(what)") }
            try? await Task.sleep(for: .milliseconds(2))
        }
    }

    private func instance(_ state: CloudState, report: StopReport? = nil, sessions: Int = 1) -> CloudInstance {
        CloudInstance(kind: "sandbox", instance: "box", name: "sandbox-box", state: state,
                      sessions: (0..<sessions).map { .init(id: "s\($0)", title: "Session \($0)") }, stopReport: report)
    }

    private func row(_ instance: CloudInstance, _ action: CloudAction? = nil, unknown: Bool = false) -> CloudRow {
        CloudRow(instance, action, unknown: unknown, computer: "Studio")
    }

    // MARK: What a stop or a start is called (I3)

    func testAStopIsRequestedUntilTheComputerReportsIt() {
        let asked = CloudAction(.stop, until: .distantFuture)
        let waiting = row(instance(.available), asked)
        XCTAssertEqual(waiting.pill, "Stop requested")
        XCTAssertEqual(waiting.buttons, [], "a second tap sends no second request")
        XCTAssertFalse(waiting.notes.joined().contains("Not billing"))

        let late = row(instance(.available), asked, unknown: true)
        XCTAssertEqual(late.pill, "Not known")
        XCTAssertEqual(late.buttons, [.checkAgain, .stop])

        let stopped = row(instance(.stopped))
        XCTAssertEqual(stopped.notes, ["Not billing now. Resume starts billing."])
        XCTAssertFalse(row(instance(.stopped), asked).atRest, "not while a request is open")
    }

    func testAStopThatDidNotWorkCanBeAskedAgain() {
        let still = row(instance(.stopping, report: .stillRunning), CloudAction(.stop, until: .distantFuture))
        XCTAssertEqual(still.pill, "Still running")
        XCTAssertEqual(still.buttons, [.stop])
        XCTAssertEqual(row(instance(.stopped, report: .stopping)).buttons, [], "a report is not yet a stop")
    }

    func testOnlyAStoppedStateAnswersAStop() {
        let state = CloudPageState()
        state.actions["sandbox/box"] = CloudAction(.stop, until: .distantFuture)
        for other in [CloudState.available, .starting, .stopping, .unavailable, .unknown] {
            state.observe("sandbox/box", other)
            XCTAssertNotNil(state.actions["sandbox/box"], "\(other) does not say it stopped")
        }
        state.observe("sandbox/box", .stopped)
        XCTAssertNil(state.actions["sandbox/box"])
    }

    // MARK: Who can be stopped (I6)

    func testAnythingThatRunsOrMayRunCanBeStopped() {
        XCTAssertTrue(instance(.available).canStop)
        XCTAssertTrue(instance(.starting).canStop)
        XCTAssertTrue(instance(.unavailable).canStop)
        XCTAssertTrue(instance(.stopping, report: .stillRunning).canStop)
        XCTAssertFalse(instance(.stopping).canStop)
        XCTAssertFalse(instance(.stopped).canStop)
        XCTAssertFalse(instance(.unknown).canStop)
    }

    // MARK: Reading again (I3, M2)

    func testReadingGoesOnWhileAStopIsAskedAndEndsAsNotKnown() async {
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        ticking(store, step: 10)
        backend.sampleCloud = CloudList(instances: [instance(.available)])
        store.cloudRequested(.stop, "sandbox/box")
        await store.followCloud()
        XCTAssertGreaterThan(backend.cloudReads, 2)
        XCTAssertTrue(store.cloudUnknown(store.cloud.actions["sandbox/box"]!), "not guessed to be done")

        let reads = backend.cloudReads
        backend.sampleCloud = CloudList(instances: [instance(.stopped)])
        await store.checkCloudAgain("sandbox/box")
        XCTAssertEqual(backend.cloudReads, reads + 1)
        XCTAssertNil(store.cloud.actions["sandbox/box"])
    }

    func testAListWithNothingMovingIsReadOnce() async {
        let backend = SampleBackend(delay: .zero)
        ticking(backend.store, step: 1)
        backend.sampleCloud = CloudList(instances: [instance(.available)])
        await backend.store.followCloud()
        XCTAssertEqual(backend.cloudReads, 1)
    }

    // MARK: Archiving (I5)

    private func archive(refused: Bool = false, state: CloudState) async -> (SampleBackend, SessionSummary) {
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        ticking(store, step: 10)
        let session = store.sessions[0]
        backend.sampleArchiveRefused = refused
        backend.sampleCloud = CloudList(instances: [
            CloudInstance(kind: "sandbox", instance: "box", name: "sandbox-box", state: state, sessions: [.init(id: session.id, title: "One")]),
        ])
        store.archiveCloud(session, stop: true)
        await wait("an outcome") { store.toast != nil && store.toast != "Archive requested" }
        return (backend, session)
    }

    func testAnArchiveTheComputerRefusedIsSaid() async {
        let (backend, session) = await archive(refused: true, state: .available)
        XCTAssertEqual(backend.store.toast, "Not archived. See \(backend.store.computer.name) for why. The instance may still run.")
        XCTAssertTrue(backend.store.sessions.contains { $0.id == session.id })
        XCTAssertNil(backend.store.cloud.actions["sandbox/box"])
    }

    func testAnArchiveSaysStoppedOnlyWhenTheInstanceReportsIt() async {
        let (running, session) = await archive(state: .available)
        XCTAssertEqual(running.store.toast, "Archived. Not known whether the instance stopped. Check Cloud.")
        XCTAssertFalse(running.store.sessions.contains { $0.id == session.id })
        let (stopped, _) = await archive(state: .stopped)
        XCTAssertEqual(stopped.store.toast, "Archived. The instance has stopped.")
    }

    // MARK: Removing an account, project settings, updates (I4, M3, M6)

    func testARemovalShowsTheComputersOwnLines() {
        let plan = Wire.removalPlan(["planId": "1", "accountId": "team", "lines": ["Delete 1 sandbox.", "Unpushed work is lost."]], names: [:])
        XCTAssertEqual(plan?.lines, ["Delete 1 sandbox.", "Unpushed work is lost."])
        XCTAssertEqual(Wire.removalPlan(["planId": "1", "accountId": "team"], names: [:])?.lines, [])
    }

    func testAProjectChangeSendsOnlyWhatWasChanged() {
        let old = CloudSettingsInfo.Project(id: "p", name: "notes", backend: "sandbox", branch: "main", account: "team")
        var new = old
        new.backend = "codespace"
        XCTAssertEqual(Set(Wire.cloudChange(.project(new, from: old)).keys), ["projectId", "defaultBackend"])
    }

    func testAnUpdateThatFailedIsNotUpToDate() {
        let failed = UpdateStatus(current: "1.0.0", latest: "1.1.0", available: true, lastFailure: "No space left")
        XCTAssertTrue(failed.ends(updateFrom: "1.0.0"))
        XCTAssertEqual(failed.problem, "No space left")
        let unchecked = UpdateStatus(current: "1.0.0", latest: "", available: false, checkError: "The feed could not be read")
        XCTAssertFalse(unchecked.ends(updateFrom: "1.0.0"))
        XCTAssertTrue(UpdateStatus(current: "1.1.0", latest: "1.1.0", available: false).ends(updateFrom: "1.0.0"))
    }

    // MARK: Signing out the others, forgetting a computer (M9, M13)

    func testASignInThatStaysIsSaid() async throws {
        let backend = SampleBackend(delay: .zero)
        backend.sampleClients.append(SignedInClient(id: "sample-tablet", name: "Tablet browser", isPhone: false, lastSeenAt: SampleBackend.now, current: false))
        let others = backend.sampleClients.filter { !$0.current }
        backend.sampleStuckClients = [others[0].id]
        do {
            try await backend.store.signOutOthers(backend)
            XCTFail("said to be done")
        } catch {
            XCTAssertEqual(error.localizedDescription, "1 other sign-in is still there. Try again.")
        }
        XCTAssertEqual(backend.sampleClients.filter { !$0.current }.map(\.id), [others[0].id], "the rest was still tried")
    }

    func testOnlyTheMarksOfAForgottenComputerGo() {
        let name = "zptah.tests.marks"
        let defaults = UserDefaults(suiteName: name)!
        defaults.removePersistentDomain(forName: name)
        defer { defaults.removePersistentDomain(forName: name) }
        let marks = LocalMarks(defaults: defaults)
        let gone = ChatRef(.session, id: "gone", title: ""), kept = ChatRef(.mono, id: "kept", title: "")
        marks.setUnread(true, gone)
        marks.setUnread(true, kept)
        marks.setReactions(["m": "+1"], in: gone)
        marks.forget([gone])
        XCTAssertFalse(marks.isUnread(gone))
        XCTAssertTrue(marks.isUnread(kept))
        XCTAssertEqual(marks.reactions(in: gone), [:])
    }

    // MARK: A checkout on no branch (PR #347)

    func testNothingLeavesACheckoutOnNoBranch() {
        let detached = GitStatus(branch: "4f2a9c1", upstream: false, ahead: 2, aheadOfDefault: 2, detached: true)
        XCTAssertNil(detached.syncStep)
        XCTAssertFalse(detached.canCreatePullRequest)
        XCTAssertNil(PushStep.commitAndPush.on(detached))
        XCTAssertEqual(Wire.gitStatus(["branch": "4f2a9c1", "detached": true]).detached, true)
        XCTAssertEqual(Wire.gitStatus(["branch": "main"]).detached, false, "an older computer does not say")
    }

    func testAnActionSendsTheBranchAndCommitThatWereConfirmed() async {
        let ref = ProjectRef(projectId: "p", name: "shop")
        let expected = GitExpectation(branch: "main", head: "a1")
        for action in [GitAction.commit(message: "m", push: true), .sync, .pullRequest] {
            let params = Wire.gitActionParams(ref, action, expected: expected)
            XCTAssertEqual(params["expectedBranch"] as? String, "main")
            XCTAssertEqual(params["expectedHead"] as? String, "a1")
        }
        XCTAssertNil(Wire.gitActionParams(ref, .stageAll, expected: expected)["expectedHead"])
        XCTAssertNil(Wire.gitStatus(["branch": "main"]).expectation, "an older computer is sent nothing extra")
        XCTAssertEqual(Wire.gitStatus(["branch": "main", "head": "a1"]).expectation, expected)
        XCTAssertFalse(GitStatus(branch: "main", head: "a1").pushesTheSame(as: GitStatus(branch: "main", head: "b2")))

        // The commit sheet keeps what it opened with, also when the branch is read again under it.
        let backend = SampleBackend(delay: .zero)
        let store = backend.store
        store.project.open(ref)
        store.project.git = .value(GitStatus(branch: "main", head: "a1"))
        store.project.sheet = .commit
        store.project.git = .value(GitStatus(branch: "main", head: "b2"))
        XCTAssertEqual(store.project.commitSeen?.expectation, expected)
    }

    // MARK: The terminal (M14 and on)

    private func terminal() async throws -> (SampleBackend, String) {
        let backend = SampleBackend(delay: .zero)
        let id = try await backend.openTerminal(project: "storefront", folder: "Project root")
        return (backend, id)
    }

    func testKeysGoInTheOrderTypedAndNeverOverANewConnection() async throws {
        let (backend, id) = try await terminal()
        let state = backend.store.terminal
        var sent: [String] = []
        var open: CheckedContinuation<Void, Never>?
        state.enqueue(id) {
            await withCheckedContinuation { open = $0 }
            sent.append("a")
        }
        state.enqueue(id) { sent.append("b") }
        await wait("the first is being sent") { open != nil }
        open?.resume()
        await wait("both") { sent == ["a", "b"] }

        open = nil
        state.enqueue(id) { await withCheckedContinuation { open = $0 } }
        state.enqueue(id) { sent.append("late") }
        await wait("sending") { open != nil }
        let at = state.terminals.firstIndex { $0.id == id }!
        state.terminals[at].status = .reconnecting
        state.enqueue(id) { sent.append("while gone") }
        state.terminals[at].status = .connected
        open?.resume()
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(sent, ["a", "b"])
    }

    func testSeveralPastedLinesAreAskedAboutUnlessTheProgramTakesThemAsPasted() async throws {
        let (backend, id) = try await terminal()
        let store = backend.store
        store.pasteInTerminal("one\ntwo", id)
        XCTAssertEqual(store.terminal.pasting, "one\ntwo")
        store.terminal.pasting = nil
        store.terminal.output("\u{1B}[?2004h", of: id)
        XCTAssertEqual(store.terminal.buffers[id]?.bracketedPaste, true)
        store.pasteInTerminal("one\ntwo", id)
        XCTAssertNil(store.terminal.pasting)
        store.terminal.output("\u{1B}[?2004l", of: id)
        XCTAssertEqual(store.terminal.buffers[id]?.bracketedPaste, false)
    }
}
