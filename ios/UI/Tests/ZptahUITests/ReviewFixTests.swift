import UIKit
import XCTest
@testable import ZptahSampleData
@testable import ZptahUI

/// The findings of the review of the vault, Files, Changes and Git.
@MainActor
final class ReviewFixTests: XCTestCase {
    private let staging = Samples.vault[0]

    private func sample() -> SampleBackend {
        let backend = SampleBackend(delay: .zero)
        backend.store.vault.list = .loaded(Samples.vault)
        return backend
    }

    private func typedForm(_ store: AppStore) {
        store.path = [.vault(.list)]
        store.openVaultForm(nil)
        store.vault.draft = VaultDraft(name: "New", value: "fake", note: "words")
    }

    // MARK: Clearing (M3, M4, M5, M16)

    func testGoingOfflineClearsTheVaultAndNotTheWordsTyped() {
        let store = sample().store
        typedForm(store)
        store.vault.show(VaultSecret("fake"), of: staging.id)
        store.vault.query = "sta"
        store.computer.status = .reconnecting
        XCTAssertEqual(store.vault.list, .loading)
        XCTAssertEqual(store.vault.query, "")
        XCTAssertNil(store.vault.revealed)
        XCTAssertTrue(store.vault.draft.value.isEmpty)
        XCTAssertEqual(store.vault.draft.note, "words")
    }

    func testLosingControlClearsEverythingOfTheForm() {
        let store = sample().store
        store.path = [.vault(.list)]
        store.openVaultForm(staging)
        store.vault.draft.value = VaultSecret("fake")
        store.computer.canControl = false
        XCTAssertEqual(store.vault.list, .loading)
        XCTAssertNil(store.vault.editing)
        XCTAssertEqual(store.vault.draft.note, "")
        XCTAssertEqual(store.vault.draft.username, "")
        XCTAssertTrue(store.vault.draft.value.isEmpty)
    }

    func testTheAppGoingAwayClearsOnTheStoreWithoutAnyView() {
        let store = sample().store
        typedForm(store)
        store.vault.show(VaultSecret("fake"), of: staging.id)
        NotificationCenter.default.post(name: UIApplication.willResignActiveNotification, object: nil)
        XCTAssertNil(store.vault.revealed)
        XCTAssertFalse(store.vault.draft.value.isEmpty)
        NotificationCenter.default.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        XCTAssertTrue(store.vault.draft.value.isEmpty)
    }

    func testAPageOverTheFormTakesTheValueAndSavingRemovesTheFormUnderIt() async {
        let store = sample().store
        typedForm(store)
        let chat = AppStore.Route.chat(ChatRef(.session, id: "s1", title: "One"))
        store.path.append(chat)
        XCTAssertTrue(store.vault.draft.value.isEmpty)
        XCTAssertEqual(store.vault.draft.name, "New")
        store.closeVaultForm()
        XCTAssertEqual(store.path, [.vault(.list), chat])
    }

    func testLeavingThePagesClears() {
        let store = sample().store
        store.path = [.vault(.list), .vault(.entry(id: staging.id))]
        store.vault.show(VaultSecret("fake"), of: staging.id)
        store.path.removeLast()
        XCTAssertNil(store.vault.revealed)
        typedForm(store)
        store.path.removeLast()
        XCTAssertTrue(store.vault.draft.value.isEmpty)
        XCTAssertEqual(store.vault.draft.name, "")
    }

    /// M6: the banner's button runs the same checks as Save.
    func testARetryAfterTheValueWasTakenAsksForItAgain() {
        let store = sample().store
        store.path = [.vault(.list)]
        store.openVaultForm(staging)
        store.vault.draft.value = VaultSecret("fake")
        store.vault.draft.note = "changed"
        store.vault.enteredBackground()
        store.submitVaultForm(editing: staging)
        XCTAssertEqual(store.vault.errors.value, "The value was cleared. Type it again.")
        XCTAssertFalse(store.vault.saving)
    }

    // MARK: Site and names (M7, M14)

    func testAnUnencryptedSiteShowsAsOne() {
        XCTAssertEqual(VaultEntry(id: "1", name: "n", origin: "http://shop.example").site, "http://shop.example")
        XCTAssertEqual(VaultEntry(id: "1", name: "n", origin: "https://shop.example").site, "shop.example")
    }

    func testANameShowsItsDirectionCharacters() {
        XCTAssertEqual(HiddenText.name("photo\u{202E}gpj.exe"), "photo<U+202E>gpj.exe")
        XCTAssertEqual(HiddenText.name("src/a  b.txt"), "src/a  b.txt")
        XCTAssertTrue(PushQuestion(.sync, GitStatus(branch: "fix\u{202E}niam", ahead: 1), computer: "Mac").title.contains("<U+202E>"))
    }

    // MARK: Links (I4)

    func testOnlyWebAddressesMayBeOpened() throws {
        for text in ["https://a.example", "HTTP://a.example"] { XCTAssertTrue(MarkdownLink.isWeb(try XCTUnwrap(URL(string: text))), text) }
        for text in ["shortcuts://run-shortcut?name=x", "tel:123", "zptah://session/1", "javascript:alert(1)", "file:///etc/hosts", "notes.md"] {
            XCTAssertFalse(MarkdownLink.isWeb(try XCTUnwrap(URL(string: text))), text)
        }
    }

    // MARK: The secret field (I5)

    func testTheCursorStaysWhereTheTypingWas() throws {
        var secret = VaultSecret("abef")
        let field = SecretTextField(secret: .init(get: { secret }, set: { secret = $0 }), typing: .constant(true), label: "Value")
        let coordinator = field.makeCoordinator()
        let box = UITextField()
        SecretTextField.harden(box)
        box.text = "abef"
        XCTAssertFalse(coordinator.textField(box, shouldChangeCharactersIn: NSRange(location: 2, length: 0), replacementString: "c"))
        let selected = try XCTUnwrap(box.selectedTextRange)
        XCTAssertEqual(box.offset(from: box.beginningOfDocument, to: selected.start), 3)
        XCTAssertEqual(box.text, "abcef")
    }

    // MARK: Git (I2, M9, M10)

    private func gitPage(_ git: GitStatus) -> SampleBackend {
        let backend = sample()
        let store = backend.store
        backend.sampleGit = git
        store.project.open(Samples.storefront)
        store.project.git = .value(git)
        return backend
    }

    func testTheQuestionNamesTheBranchAsItIsNow() async {
        let backend = gitPage(GitStatus(branch: "fix/x", ahead: 1))
        let store = backend.store
        backend.sampleGit = GitStatus(branch: "main", ahead: 1)
        await store.askPush(Samples.storefront, .sync)
        XCTAssertEqual(store.project.sheet, .confirm(.sync))
        let question = PushQuestion(.sync, try! XCTUnwrap(store.project.asked), computer: "Mac")
        XCTAssertEqual(question.title, "Push to main?")
        XCTAssertTrue(question.toDefault)
    }

    func testABranchThatChangedSinceTheQuestionIsAskedAboutAgainAndNotPushed() async {
        let asked = GitStatus(branch: "fix/x", ahead: 1)
        for changed in [GitStatus(branch: "main", ahead: 1), GitStatus(branch: "fix/x", remote: "fork", ahead: 1), GitStatus(branch: "fix/x", ahead: 2)] {
            let backend = gitPage(asked)
            let store = backend.store
            await store.askPush(Samples.storefront, .sync)
            backend.sampleGit = changed
            await store.push(Samples.storefront, .sync)
            XCTAssertEqual(store.project.sheet, .confirm(.sync))
            XCTAssertTrue(store.project.askedAgain)
            XCTAssertEqual(store.project.asked, changed)
            XCTAssertEqual(backend.sampleGit, changed, "nothing was sent")
            // Confirmed again, it goes.
            await store.push(Samples.storefront, .sync)
            XCTAssertNil(store.project.sheet)
            XCTAssertEqual(backend.sampleGit.ahead, 0)
        }
    }

    /// The app uses this to tell a first try again from a commit of newly staged files (hhoangg/zptah#347).
    func testACommitAndPushSaysWhetherFilesAreStagedNow() async {
        for staged in [true, false] {
            let git = GitStatus(branch: "fix/x", ahead: 1, head: "a1")
            let backend = Recording(git: git, files: [ChangedFile(path: "a.ts", staged: staged, unstaged: !staged)])
            let store = backend.store
            await store.askPush(Samples.storefront, .commitAndPush)
            await store.push(Samples.storefront, .commitAndPush)
            XCTAssertEqual(backend.sent.map { $0?.staged }, [staged])
        }
    }

    func testTheRedWarningStandsForTheDefaultBranchAndForAnUnknownOne() {
        for step in [PushStep.sync, .publish, .commitAndPush] {
            XCTAssertTrue(PushQuestion(step, GitStatus(branch: "main"), computer: "Mac").toDefault)
            XCTAssertTrue(PushQuestion(step, GitStatus(branch: "work", defaultBranch: ""), computer: "Mac").toDefault)
            XCTAssertFalse(PushQuestion(step, GitStatus(branch: "work"), computer: "Mac").toDefault)
        }
    }

    func testCommitAndPushBehindSaysThePushWillBeRejected() {
        let behind = GitStatus(branch: "work", behind: 2)
        XCTAssertTrue(PushQuestion(.commitAndPush, behind, computer: "Mac").message.contains("the push will be rejected"))
        XCTAssertFalse(PushQuestion(.commitAndPush, behind, computer: "Mac").message.contains("First brings in"))
        XCTAssertTrue(PushQuestion(.sync, behind, computer: "Mac").message.contains("First brings in 2 commits"))
    }

    func testSyncIsNotOfferedWithNothingToSendOrFetch() {
        XCTAssertNil(GitStatus(branch: "work").syncStep)
        XCTAssertEqual(GitStatus(branch: "work", ahead: 1).syncStep, .sync)
        XCTAssertEqual(GitStatus(branch: "work", behind: 1).syncStep, .sync)
        XCTAssertEqual(GitStatus(branch: "work", upstream: false).syncStep, .publish)
    }

    func testAPartlyStagedFileCountsForTheCommit() {
        let changes = ProjectChanges(branch: "work", files: [ChangedFile(path: "a", staged: true, unstaged: true), ChangedFile(path: "b")])
        XCTAssertEqual(changes.committed.map(\.path), ["a"])
        XCTAssertTrue(changes.files[0].isPartlyStaged)
        XCTAssertEqual(changes.staged, [])
    }

    /// M13: opening another project while an action runs leaves the new one alone, and coming back finds it still busy.
    func testALateAnswerStaysWithItsProject() async {
        let backend = SampleBackend(delay: .milliseconds(100))
        let store = backend.store
        let first = Samples.storefront
        var other = first
        other.projectId = "other"
        store.project.open(first)
        let action = Task { await store.runGit(first, .generate) }
        try? await Task.sleep(for: .milliseconds(20))
        store.project.open(other)
        XCTAssertFalse(store.project.working)
        store.project.open(first)
        XCTAssertTrue(store.project.working)
        store.project.open(other)
        store.project.message = "mine"
        let reply = await action.value
        XCTAssertNil(reply)
        XCTAssertEqual(store.project.message, "mine")
        XCTAssertNil(store.project.problem)
    }

    /// M13: a walk over the folders of a project that is closed by now reads nothing into the open one.
    func testAFolderOfAClosedProjectIsNotRead() async {
        let store = sample().store
        var other = Samples.storefront
        other.projectId = "other"
        store.project.open(other)
        await store.loadFolder(Samples.storefront, "src")
        XCTAssertNil(store.project.folders["src"])
    }

    // MARK: Shared copies (M12)

    func testASharedCopyIsGoneOnceItIsRemoved() throws {
        let url = try XCTUnwrap(ShareFile.url(name: "notes.txt", data: Data("words".utf8)))
        XCTAssertTrue(FileManager.default.fileExists(atPath: url.path))
        ShareFile.remove(url)
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
    }
}

/// A computer that remembers what each Git action was confirmed against.
@MainActor private final class Recording: ChangesBackend {
    let store = AppStore(computer: Computer(name: "Mac", status: .online, canControl: true))
    let git: GitStatus
    let files: [ChangedFile]
    private(set) var sent: [GitExpectation?] = []
    var canPush: Bool { true }

    init(git: GitStatus, files: [ChangedFile]) {
        self.git = git
        self.files = files
        store.backend = self
        store.project.open(Samples.storefront)
        store.project.git = .value(git)
        store.project.message = "words"
    }

    func refresh() async {}
    func open(_ chat: ChatStore) {}
    func close(_ chat: ChatStore) {}
    func send(_ text: String, to chat: ChatStore) async throws {}
    func stop(_ chat: ChatStore) async throws {}
    func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async throws {}
    func answer(_ question: QuestionRequest, in chat: ChatStore, with answer: QuestionAnswer?) async throws {}
    func switchComputer() {}
    func projectChanges(_ ref: ProjectRef) async throws -> ProjectChanges { ProjectChanges(branch: git.branch, files: files) }
    func projectGit(_ ref: ProjectRef) async throws -> GitStatus { git }
    func gitAction(_ ref: ProjectRef, _ action: GitAction, expected: GitExpectation?) async throws -> GitReply {
        sent.append(expected)
        return GitReply()
    }
}
