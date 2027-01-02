import CoreGraphics
import ImageIO
import UniformTypeIdentifiers
import XCTest
@testable import ZptahSampleData
@testable import ZptahGroup
@testable import ZptahUI

/// The rules of the share sheet (5.3).
@MainActor
final class ShareTests: XCTestCase {
    private var folder: SharedFolder!
    private var scratch: ShareScratch!
    private var temp: URL!

    override func setUp() async throws {
        temp = FileManager.default.temporaryDirectory.appendingPathComponent("share-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
        folder = SharedFolder(url: temp.appendingPathComponent("group"))
        scratch = ShareScratch(root: temp.appendingPathComponent("scratch"))
    }

    override func tearDown() async throws { try? FileManager.default.removeItem(at: temp) }

    private func model(_ backend: SampleShareBackend, content: SharedContent = SharedContent(text: "hello")) async -> ShareModel {
        let model = ShareModel(backend: backend, ledger: FileShareLedger(folder: folder), scratch: scratch)
        await model.start { _ in content }
        return model
    }

    private func file(_ name: String, bytes: Int) throws -> URL {
        let url = temp.appendingPathComponent(name)
        try Data(count: bytes).write(to: url)
        return url
    }

    private func picture(_ name: String, width: Int, height: Int) throws -> URL {
        let url = temp.appendingPathComponent(name)
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        context.setFillColor(CGColor(red: 1, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        return url
    }

    // MARK: Sent, not known, and the same id again

    func testAFailureSaysItsOwnSentenceNotTheNameOfTheError() async {
        let model = ShareModel(backend: UnreachableBackend(), ledger: FileShareLedger(folder: folder), scratch: scratch)
        await model.loadComputers()
        XCTAssertEqual(model.link, .failed("The server cannot be reached."))
    }

    func testNothingIsSentUntilSendIsTapped() async {
        let backend = SampleShareBackend()
        let model = await model(backend)
        XCTAssertEqual(model.computerId, "studio")
        XCTAssertEqual(model.target, .mono("sample-pixel"), "the last one used is chosen")
        XCTAssertTrue(model.canSend)
        XCTAssertTrue(backend.sent.isEmpty)
        await model.send()
        XCTAssertEqual(backend.sent.count, 1)
        XCTAssertEqual(backend.sent[0].request.computerId, "studio")
        XCTAssertEqual(backend.sent[0].request.params["conversationId"] as? String, "mono:sample-pixel")
        XCTAssertEqual(model.phase, .sent)
    }

    func testALostAnswerIsNotCalledSent() async {
        let backend = SampleShareBackend()
        backend.outcome = .unknown
        let model = await model(backend)
        await model.send()
        XCTAssertEqual(model.phase, .unknown)
        XCTAssertEqual(ShareOutcome.desktop(code: "timeout", message: "The desktop did not answer in time"), .unknown)
        XCTAssertEqual(ShareOutcome.desktop(code: nil, message: "Desktop did not answer"), .unknown)
        XCTAssertEqual(ShareOutcome.desktop(code: nil, message: "Desktop is still working on this; try again"), .unknown)
        XCTAssertEqual(ShareOutcome.desktop(code: "wake_required", message: ""), .needsWake)
        XCTAssertEqual(ShareOutcome.desktop(code: nil, message: "Session is no longer available"), .gone)
    }

    func testTryingAgainSendsTheSameRequestUnderTheSameId() async {
        let backend = SampleShareBackend()
        backend.outcome = .unknown
        let model = await model(backend)
        await model.send()
        // Neither the place nor the computer can change while it may have arrived.
        model.choose(.session("sample-cart"))
        await model.choose(computer: "build")
        model.note = "changed afterwards"
        XCTAssertEqual(model.target, .mono("sample-pixel"))
        XCTAssertEqual(model.computerId, "studio")
        // Not reachable now: still not known.
        backend.outcome = .notSent
        await model.send()
        XCTAssertEqual(model.phase, .unknown)
        backend.outcome = .sent
        await model.send()
        XCTAssertEqual(model.phase, .sent)
        XCTAssertEqual(backend.sent.count, 3)
        XCTAssertEqual(Set(backend.sent.map(\.commandId)).count, 1)
        XCTAssertTrue(backend.sent.allSatisfy { $0.request == backend.sent[0].request })
    }

    func testTheIdOutlivesTheSheetUntilTheComputerConfirms() async {
        let backend = SampleShareBackend()
        backend.outcome = .unknown
        let first = await model(backend)
        await first.send()
        first.cancel()
        let again = await model(backend)
        backend.outcome = .sent
        await again.send()
        XCTAssertEqual(backend.sent[0].commandId, backend.sent[1].commandId)
        // Confirmed: sharing the same thing later is a new message.
        let later = await model(backend)
        await later.send()
        XCTAssertNotEqual(backend.sent[1].commandId, backend.sent[2].commandId)
    }

    /// An old receipt must not answer the same link shared days later.
    func testAnUnconfirmedIdRunsOut() {
        let start = Date(timeIntervalSince1970: 1_800_000_000)
        let at = { (seconds: TimeInterval) in FileShareLedger(folder: self.folder, now: { start.addingTimeInterval(seconds) }) }
        let id = at(0).commandId(for: "x")
        XCTAssertEqual(at(FileShareLedger.lifetime - 1).commandId(for: "x"), id)
        XCTAssertNotEqual(at(3 * FileShareLedger.lifetime).commandId(for: "x"), id)
    }

    func testARetryKeepsItsIdWhenTheLedgerCannotBeWritten() async throws {
        // A file where the folder should be: nothing can be written.
        let blocked = temp.appendingPathComponent("blocked")
        try Data().write(to: blocked)
        let backend = SampleShareBackend()
        backend.outcome = .unknown
        let model = ShareModel(backend: backend, ledger: FileShareLedger(folder: SharedFolder(url: blocked)), scratch: scratch)
        await model.start { _ in SharedContent(text: "hello") }
        await model.send()
        backend.outcome = .sent
        await model.send()
        XCTAssertEqual(backend.sent.count, 2)
        XCTAssertEqual(backend.sent[0].commandId, backend.sent[1].commandId)
    }

    /// Agreeing to start a billed instance is for that send, not for the next one.
    func testTheWakeChoiceDoesNotStick() async {
        let backend = SampleShareBackend()
        backend.outcome = .needsWake
        let model = await model(backend)
        await model.send()
        backend.outcome = .gone
        await model.wakeAndSend()
        XCTAssertEqual(backend.sent.last?.request.params["wake"] as? Bool, true)
        model.note = "another message"
        await model.send()
        XCTAssertEqual(backend.sent.count, 3)
        XCTAssertNil(backend.sent.last?.request.params["wake"])
        XCTAssertFalse(model.wake)
    }

    func testAnotherMessageHasAnotherId() {
        let base = ShareRequest(computerId: "a", target: .conversation("s", wake: false), text: "x", attachments: [ComposerAttachment(name: "a", mimeType: "b", data: Data([1]))])
        var other = base
        other.attachments[0].data = Data([2])
        XCTAssertNotEqual(base.fingerprint, other.fingerprint)
        other = base
        other.computerId = "b"
        XCTAssertNotEqual(base.fingerprint, other.fingerprint)
        other = base
        other.target = .conversation("s", wake: true)
        XCTAssertNotEqual(base.fingerprint, other.fingerprint)
    }

    func testStoppingTheWaitIsNotCalledCancelled() async {
        let backend = SampleShareBackend()
        backend.outcome = nil
        let model = await model(backend)
        let sending = Task { await model.send() }
        await waitUntil { backend.sent.count == 1 }
        model.stopWaiting()
        XCTAssertEqual(model.phase, .unknown)
        sending.cancel()
    }

    func testWakingIsAskedAndIsItsOwnSend() async {
        let backend = SampleShareBackend()
        backend.outcome = .needsWake
        let model = await model(backend)
        await model.send()
        XCTAssertEqual(model.failure, .needsWake)
        XCTAssertNil(backend.sent[0].request.params["wake"])
        backend.outcome = .sent
        await model.wakeAndSend()
        XCTAssertEqual(backend.sent[1].request.params["wake"] as? Bool, true)
    }

    // MARK: Who and where

    func testWithoutASignInItSaysSo() async {
        let backend = SampleShareBackend()
        backend.signedOut = true
        let model = await model(backend)
        XCTAssertEqual(model.phase, .signedOut)
        await model.send()
        XCTAssertTrue(backend.sent.isEmpty)
    }

    func testSigningOutBetweenOpeningAndSendingIsSaid() async {
        let backend = SampleShareBackend()
        let model = await model(backend)
        backend.outcome = .signedOut
        await model.send()
        XCTAssertEqual(model.phase, .signedOut)
    }

    func testAReadOnlyPhoneCannotSend() async {
        let backend = SampleShareBackend()
        backend.canControl = false
        let model = await model(backend)
        XCTAssertTrue(model.readOnly)
        XCTAssertFalse(model.canSend)
        await model.send()
        XCTAssertTrue(backend.sent.isEmpty)
    }

    func testAnotherComputerForgetsWhatWasChosenOnTheLast() async {
        let backend = SampleShareBackend()
        let model = await model(backend)
        XCTAssertNotNil(model.target)
        backend.openError = .offline
        await model.choose(computer: "build")
        XCTAssertNil(model.target)
        XCTAssertNil(model.workspace)
        XCTAssertEqual(model.link, .offline)
        XCTAssertFalse(model.canSend)
    }

    func testALateAnswerOfTheComputerLeftIsDropped() async {
        let backend = SlowBackend()
        let model = ShareModel(backend: backend, ledger: SampleLedger(), scratch: scratch)
        let start = Task { await model.start { _ in SharedContent(text: "x") } }
        await waitUntil { backend.waiting["studio"] != nil }
        let other = Task { await model.choose(computer: "build") }
        await waitUntil { backend.waiting["build"] != nil }
        backend.answer("build", monos: "build-mono")
        await other.value
        backend.answer("studio", monos: "studio-mono")
        await start.value
        XCTAssertEqual(model.computerId, "build")
        XCTAssertEqual(model.workspace?.monos.map(\.id), ["build-mono"])
    }

    func testANewSessionNeedsAFirstMessage() async {
        let backend = SampleShareBackend()
        var content = SharedContent()
        content.files = [SharedFile(name: "a.csv", mimeType: "text/csv", url: try? file("a.csv", bytes: 3), size: 3)]
        let model = await model(backend, content: content)
        model.choose(.newSession)
        await model.choose(project: "p-storefront")
        XCTAssertFalse(model.canSend)
        model.note = "Find them"
        XCTAssertTrue(model.canSend)
        await model.send()
        XCTAssertEqual(backend.sent[0].request.method, "session.start")
        XCTAssertNil(backend.sent[0].request.params["runtimeMode"])
        XCTAssertEqual(backend.sent[0].request.params["workspaceMode"] as? String, "worktree")
    }

    // MARK: Untrusted content

    func testNamesKeepNoPathAndNoHiddenCharacters() {
        XCTAssertEqual(ShareRules.fileName("../../etc/passwd"), "passwd")
        XCTAssertEqual(ShareRules.fileName("a\\b\\c.txt"), "c.txt")
        XCTAssertEqual(ShareRules.fileName("evil\u{202E}txt.exe"), "eviltxt.exe")
        XCTAssertEqual(ShareRules.fileName("a\nb\u{0}.png"), "ab.png")
        XCTAssertEqual(ShareRules.fileName("..."), "shared-file")
        XCTAssertEqual(ShareRules.fileName("/"), "shared-file")
        let long = ShareRules.fileName(String(repeating: "x", count: 400) + ".csv")
        XCTAssertEqual(long.count, 120)
        XCTAssertTrue(long.hasSuffix(".csv"))
    }

    func testOnlyWebAddressesAreLinksAndOwnFilesAreNotRead() throws {
        XCTAssertNil(ShareRules.webLink(URL(string: "file:///etc/passwd")!))
        XCTAssertNil(ShareRules.webLink(URL(string: "zptah://session/x")!))
        XCTAssertNil(ShareRules.webLink(URL(string: "javascript:alert(1)")!))
        XCTAssertNotNil(ShareRules.webLink(URL(string: "https://docs.example/a")!))
        let kept = folder.url
        try FileManager.default.createDirectory(at: kept, withIntermediateDirectories: true)
        let inside = kept.appendingPathComponent("share-ids.json")
        try Data().write(to: inside)
        let link = temp.appendingPathComponent("way-in")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: inside)
        XCTAssertFalse(ShareRules.isReadable(inside, keptIn: [kept]))
        XCTAssertFalse(ShareRules.isReadable(link, keptIn: [kept]))
        XCTAssertFalse(ShareRules.isReadable(URL(string: "https://x.example")!, keptIn: []))
        XCTAssertTrue(ShareRules.isReadable(try file("ok", bytes: 1), keptIn: [kept]))
    }

    func testAFileOverTheLimitIsNeverCopied() throws {
        let big = try file("big.mov", bytes: ShareLimits.maxEncodedBytes)
        let taken = try XCTUnwrap(ShareFiles.take(big, suggestedName: nil, type: .quickTimeMovie, into: scratch))
        XCTAssertNil(taken.url)
        XCTAssertFalse(FileManager.default.fileExists(atPath: scratch.folder.path))
    }

    func testALargePictureIsScaledAndATooLargeOneIsNotOpened() throws {
        let wide = try picture("wide.png", width: 4096, height: 1024)
        let taken = try XCTUnwrap(ShareFiles.take(wide, suggestedName: "shot", type: .png, into: scratch))
        XCTAssertEqual(taken.name, "shot.jpg")
        XCTAssertEqual(taken.scaledTo, 2048)
        let source = try XCTUnwrap(CGImageSourceCreateWithURL(try XCTUnwrap(taken.url) as CFURL, nil))
        let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        XCTAssertEqual(properties?[kCGImagePropertyPixelWidth] as? Int, 2048)
        let small = try XCTUnwrap(ShareFiles.take(try picture("small.png", width: 10, height: 10), suggestedName: nil, type: .png, into: scratch))
        XCTAssertEqual(small.mimeType, "image/png")
        XCTAssertNil(small.scaledTo)
    }

    func testTheShareSheetsProvidersAreReadByKind() async throws {
        let note = try file("orders.csv", bytes: 12)
        let item = NSExtensionItem()
        item.attachments = [
            try XCTUnwrap(NSItemProvider(contentsOf: note)),
            NSItemProvider(object: URL(string: "https://docs.example/a")! as NSURL),
            NSItemProvider(object: "some words" as NSString),
        ]
        let content = await ShareIntake.read([item], scratch: scratch, keptIn: [folder.url])
        XCTAssertEqual(content.files.map(\.name), ["orders.csv"])
        XCTAssertEqual(content.link?.absoluteString, "https://docs.example/a")
        XCTAssertEqual(content.text, "some words")
        XCTAssertFalse(content.unsupported)
    }

    func testAFileAddressGivenAsAWebAddressIsNotRead() async {
        let item = NSExtensionItem()
        item.attachments = [NSItemProvider(item: URL(string: "file:///etc/hosts")! as NSURL, typeIdentifier: UTType.url.identifier)]
        let content = await ShareIntake.read([item], scratch: scratch, keptIn: [])
        XCTAssertNil(content.link)
        XCTAssertTrue(content.files.isEmpty)
        XCTAssertTrue(content.unsupported)
    }

    func testMoreThanTenFilesAreCountedAndOnlyTenRead() async throws {
        let item = NSExtensionItem()
        item.attachments = try (0..<14).map { try XCTUnwrap(NSItemProvider(contentsOf: try file("f\($0).txt", bytes: 2))) }
        let content = await ShareIntake.read([item], scratch: scratch, keptIn: [])
        XCTAssertEqual(content.chosen, 14)
        XCTAssertTrue(content.tooMany)
        XCTAssertEqual(content.files.count, 10)
    }

    func testTextOverTheLimitIsNotTaken() async {
        let item = NSExtensionItem()
        item.attachments = [NSItemProvider(object: String(repeating: "a", count: ShareLimits.maxTextBytes + 1) as NSString)]
        let content = await ShareIntake.read([item], scratch: scratch, keptIn: [])
        XCTAssertNil(content.text)
        XCTAssertEqual(content.tooLarge.count, 1)
    }

    func testTheLimitsAreThoseOfTheComposer() {
        XCTAssertEqual(ShareLimits.maxFiles, AttachmentRules.maxFiles)
        XCTAssertEqual(ShareLimits.maxEncodedBytes, AttachmentRules.maxEncodedBytes)
        XCTAssertEqual(Double(ShareLimits.maxImageSide), AttachmentRules.maxImageSide)
        XCTAssertEqual(ShareLimits.maxImageAsIsBytes, AttachmentRules.maxAsIsBytes)
    }

    func testNoCopyStaysAfterReadingOrCancelling() async throws {
        let backend = SampleShareBackend()
        let model = ShareModel(backend: backend, ledger: SampleLedger(), scratch: scratch)
        await model.start { scratch in
            let url = try! scratch.place("a.txt")
            try! Data("abc".utf8).write(to: url)
            return SharedContent(files: [SharedFile(name: "a.txt", mimeType: "text/plain", url: url, size: 3)])
        }
        XCTAssertEqual(model.attachments.map(\.data), [Data("abc".utf8)])
        XCTAssertFalse(FileManager.default.fileExists(atPath: scratch.folder.path))
        model.cancel()
        XCTAssertFalse(FileManager.default.fileExists(atPath: scratch.folder.path))
    }

    func testWipingTheSharedFolderTakesTheHeldIds() {
        let ledger = FileShareLedger(folder: folder)
        let id = ledger.commandId(for: "x")
        folder.wipe()
        XCTAssertNotEqual(ledger.commandId(for: "x"), id)
    }

    private func waitUntil(_ done: () -> Bool) async {
        for _ in 0..<2000 where !done() { try? await Task.sleep(for: .milliseconds(2)) }
        XCTAssertTrue(done())
    }
}

/// Answers `open` when the test says so.
@MainActor
private final class UnreachableBackend: ShareBackend {
    func computers() async throws -> [ShareComputer] { throw ShareError.failed("The server cannot be reached.") }
    var lastChoice: (computerId: String?, targets: [String: String]) { (nil, [:]) }
    func remember(computerId: String, target: String?) {}
    func open(_ computerId: String) async throws -> ShareWorkspace { throw ShareError.offline }
    func catalog(projectId: String) async throws -> ModelCatalog? { nil }
    func send(_ request: ShareRequest, commandId: String) async -> ShareOutcome { .notSent }
    func close() {}
}

private final class SlowBackend: ShareBackend {
    var waiting: [String: CheckedContinuation<ShareWorkspace, Error>] = [:]
    var lastChoice: (computerId: String?, targets: [String: String]) { ("studio", [:]) }
    func computers() async throws -> [ShareComputer] { [ShareComputer(id: "studio", name: "Studio Mac", online: true), ShareComputer(id: "build", name: "build-box", online: true)] }
    func remember(computerId: String, target: String?) {}
    func open(_ computerId: String) async throws -> ShareWorkspace { try await withCheckedThrowingContinuation { waiting[computerId] = $0 } }
    func catalog(projectId: String) async throws -> ModelCatalog? { nil }
    func send(_ request: ShareRequest, commandId: String) async -> ShareOutcome { .sent }
    func close() {}

    func answer(_ id: String, monos: String) {
        waiting.removeValue(forKey: id)?.resume(returning: ShareWorkspace(canControl: true, monos: [MonoSummary(id: monos, name: monos, look: MonoLook(.ghost, MonoLook.yellow), line: "", activity: .idle, at: nil)]))
    }
}
