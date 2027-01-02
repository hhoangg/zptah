import XCTest
@testable import ZptahSampleData
@testable import ZptahUI
@testable import ZptahWire

@MainActor
final class ProjectTests: XCTestCase {
    private let ref = ProjectRef(projectId: "p", worktreePath: "/work/tree", name: "storefront", branch: "fix/x")

    func testFilesMapping() {
        XCTAssertEqual(Wire.projectParams(ref)["worktreePath"] as? String, "/work/tree")
        let entries = Wire.projectEntries(["entries": [["name": "a.txt", "isDir": false], ["name": "src", "isDir": true, "ignored": true]]])
        XCTAssertEqual(entries.map(\.name), ["src", "a.txt"])
        XCTAssertEqual(Wire.fileMatches(["results": [["path": "src/a.ts", "name": "a.ts"]]]).first?.folder, "src")
        let file = Wire.projectFileContent(["path": "a.ts", "text": "let a\n", "truncated": true, "highlighted": ["palette": ["#c4b5fd", "#d4d4d4"], "lines": [[["let", 0], [" a", 1], ["?", 9]]]]])
        XCTAssertEqual(file?.lines, [[CodeRun("let", 0xC4B5FD), CodeRun(" a"), CodeRun("?")]])
        XCTAssertEqual(file?.truncated, true)
        XCTAssertNil(Wire.projectFileContent(["path": "a.ts"]))
        XCTAssertEqual(ProjectFile(path: "a", text: "one\r\ntwo\n").lines.map { $0.map(\.text).joined() }, ["one", "two"])
    }

    func testFileRefusalsKeepTheirReason() {
        XCTAssertEqual(FileFailure.from(code: "path_denied", message: "Hidden: sensitive file"), .hidden)
        XCTAssertEqual(FileFailure.from(code: "", message: "That is outside the project"), .outside)
        XCTAssertEqual(FileFailure.from(code: "", message: "File is too large to edit (maximum 8 MB)."), .tooLarge(megabytes: 8))
        XCTAssertEqual(FileFailure.from(code: "", message: "Binary files cannot be edited."), .binary)
    }

    func testChangesMapping() {
        let changes = Wire.projectChanges(["branch": "main", "files": [
            ["relative": "a.ts", "status": "added", "additions": 2, "deletions": 0, "staged": true, "unstaged": false,
             "lines": [["kind": "add", "text": "x", "newNumber": 1, "oldNumber": NSNull()]]],
            ["relative": ".env", "status": "modified", "hidden": true, "lines": []],
        ]])
        XCTAssertEqual(changes.staged.map(\.path), ["a.ts"])
        XCTAssertEqual(changes.files[0].lines, [PatchLine(.add, "x", new: 1)])
        XCTAssertTrue(changes.files[1].hidden)
        XCTAssertEqual(changes.marks, ["a.ts": "A", ".env": "M"])
        XCTAssertEqual(changes.summary, "2 files, +2")
    }

    func testOnlyAnHTTPSPullRequestAddressIsKept() {
        for bad in ["http://git.example/pr/1", "javascript:alert(1)", "https://user@git.example/pr/1", "https://git.example/a b", ""] {
            XCTAssertNil(GitStatus.webAddress(bad), bad)
        }
        XCTAssertNotNil(GitStatus.webAddress("https://git.example/pr/1"))
    }

    func testActionsAreTheDesktopsAndNoOthers() {
        XCTAssertEqual(Wire.gitActionParams(ref, .commit(message: " hi ", push: false))["message"] as? String, "hi")
        XCTAssertNil(Wire.gitActionParams(ref, .commit(message: "hi", push: false))["push"])
        XCTAssertEqual(Wire.gitActionParams(ref, .commit(message: "hi", push: true))["push"] as? Bool, true)
        XCTAssertEqual(Wire.gitActionParams(ref, .pullRequest)["action"] as? String, "pr")
        XCTAssertEqual(GitFailure.from(code: "forbidden", message: ""), .pushOff)
        XCTAssertEqual(GitFailure.from(code: "", message: "fatal: not a git repository"), .notRepository)
        XCTAssertEqual(GitFailure.from(code: "repository_changed", message: "any words"), .moved)
        XCTAssertEqual(GitFailure.from(code: "", message: "The repository changed: it is on another commit now."), .moved)
        XCTAssertEqual(GitFailure.from(code: "git", message: "The repository changed, a hook said."), .other("The repository changed, a hook said."))
    }

    func testAnEmptyMessageIsNotSent() async {
        let sample = SampleBackend(delay: .zero)
        sample.store.project.open(ref)
        let reply = await sample.store.runGit(ref, .commit(message: "  ", push: false))
        XCTAssertNil(reply)
        XCTAssertEqual(sample.store.project.problem, .emptyMessage)
    }

    func testAReadOnlyPhoneWritesNothing() async {
        let sample = SampleBackend(.readOnly, delay: .zero)
        sample.store.project.open(ref)
        let reply = await sample.store.runGit(ref, .stageAll)
        XCTAssertNil(reply)
        XCTAssertFalse(sample.store.canPushGit)
    }

    func testOpeningAnotherWorkingCopyForgetsTheLast() {
        let state = ProjectState()
        state.open(ref)
        state.message = "draft"
        state.query = "a"
        state.sheet = .commit
        state.open(ProjectRef(projectId: "q", name: "other"))
        XCTAssertEqual(state.message, "")
        XCTAssertEqual(state.query, "")
        XCTAssertNil(state.sheet)
    }

    func testUnchangedStretchesFold() {
        let lines = (1...10).map { PatchLine(.context, "\($0)") } + [PatchLine(.add, "new")]
        let blocks = DiffBlock.fold(lines)
        guard case .fold(_, let hidden) = blocks.first, case .lines(let shown) = blocks.last else { return XCTFail("\(blocks)") }
        XCTAssertEqual(hidden.count, 8)
        XCTAssertEqual(shown.map(\.text), ["9", "10", "new"])
    }
}
