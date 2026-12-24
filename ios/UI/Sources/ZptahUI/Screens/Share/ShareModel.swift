import CoreGraphics
import Foundation
import ImageIO
import Observation
import ZptahGroup

/// A computer the share sheet can send to.
public struct ShareComputer: Identifiable, Equatable, Sendable {
    public var id: String
    public var name: String
    public var online: Bool
    public var lastSeen: Date?
    /// A machine with no screen of its own, drawn as a server.
    public var server: Bool

    public init(id: String, name: String, online: Bool, lastSeen: Date? = nil, server: Bool = false) {
        self.id = id
        self.name = name
        self.online = online
        self.lastSeen = lastSeen
        self.server = server
    }
}

/// What a computer lists as places to send to.
public struct ShareWorkspace: Sendable {
    public var canControl: Bool
    public var monos: [MonoSummary]
    public var sessions: [SessionSummary]
    public var projects: [ProjectSummary]

    public init(canControl: Bool, monos: [MonoSummary] = [], sessions: [SessionSummary] = [], projects: [ProjectSummary] = []) {
        self.canControl = canControl
        self.monos = monos
        self.sessions = sessions
        self.projects = projects
    }
}

/// One message, as it will be sent. The same request twice has the same fingerprint, and so the same command id.
public struct ShareRequest: Equatable, Sendable {
    public enum Target: Equatable, Sendable {
        /// `mono:<id>` or a session id.
        case conversation(String, wake: Bool)
        case newSession(projectId: String, harness: String?, model: String?, newWorktree: Bool)
    }

    public var computerId: String
    public var target: Target
    public var text: String
    public var attachments: [ComposerAttachment]

    public var method: String {
        if case .newSession = target { "session.start" } else { "conversation.send" }
    }

    /// Only what was chosen. No `runtimeMode`: access follows the computer's default.
    public var params: [String: Any] {
        var params: [String: Any] = ["text": text]
        if !attachments.isEmpty {
            params["attachments"] = attachments.map { ["name": String($0.name.prefix(255)), "mimeType": $0.mimeType, "data": $0.data.base64EncodedString()] }
        }
        switch target {
        case .conversation(let id, let wake):
            params["conversationId"] = id
            if wake { params["wake"] = true }
        case .newSession(let project, let harness, let model, let worktree):
            params["projectId"] = project
            if let harness { params["harness"] = harness }
            if let model { params["model"] = model }
            if worktree { params["workspaceMode"] = "worktree" }
        }
        return params
    }

    public var fingerprint: String {
        var parts = [computerId, text]
        switch target {
        case .conversation(let id, let wake): parts += ["conversation.send", id, wake ? "wake" : ""]
        case .newSession(let project, let harness, let model, let worktree): parts += ["session.start", project, harness ?? "", model ?? "", worktree ? "worktree" : ""]
        }
        return FileShareLedger.fingerprint(parts.map { Data($0.utf8) } + attachments.flatMap { [Data($0.name.utf8), Data($0.mimeType.utf8), $0.data] })
    }
}

/// How a send ended. Only `sent` is the computer saying it has it.
public enum ShareOutcome: Equatable, Sendable {
    case sent
    /// The answer was lost or late: it may have arrived.
    case unknown
    /// It certainly did not leave the phone.
    case notSent
    case needsWake
    case gone
    case readOnly
    case signedOut
    /// The computer's own sentence.
    case refused(String)
}

public extension ShareOutcome {
    /// An answer of the computer that is not "done". Anything that does not say the message stayed out is unknown.
    static func desktop(code: String?, message: String) -> ShareOutcome {
        if code == "timeout" || message == "Desktop did not answer" || message.hasPrefix("Desktop is still working") { return .unknown }
        if code == "wake_required" { return .needsWake }
        if code == "read_only" { return .readOnly }
        if code == "not_found" || message.contains("no longer available") { return .gone }
        return .refused(message)
    }
}

public enum ShareError: Error, Equatable {
    case signedOut
    case offline
    case revoked
    case failed(String)
}

/// Without this, `localizedDescription` names the type and a number, and the sentence in `failed` is never shown.
extension ShareError: LocalizedError {
    public var errorDescription: String? {
        if case .failed(let message) = self { message } else { nil }
    }
}

/// The way to the computer. Only one computer is open at a time.
@MainActor
public protocol ShareBackend: AnyObject {
    /// Throws `signedOut` without a saved sign-in. The list is empty when no computer can be shared to.
    func computers() async throws -> [ShareComputer]
    /// The computer and the place chosen last time, ids only.
    var lastChoice: (computerId: String?, targets: [String: String]) { get }
    func remember(computerId: String, target: String?)
    /// Connects and reads what is there. Opening another one closes the one before.
    func open(_ computerId: String) async throws -> ShareWorkspace
    func catalog(projectId: String) async throws -> ModelCatalog?
    /// Never sends for another account than the one the list was read with.
    func send(_ request: ShareRequest, commandId: String) async -> ShareOutcome
    func close()
}

@MainActor
@Observable
public final class ShareModel {
    public enum Phase: Equatable { case loading, signedOut, compose, sending, sent, unknown }
    public enum Page: Hashable { case main, computers, targets, newSession }
    public enum Link: Equatable { case none, connecting, open, offline, revoked, failed(String) }
    public enum Target: Equatable {
        case mono(String)
        case session(String)
        case newSession

        var key: String? {
            switch self {
            case .mono(let id): "mono:\(id)"
            case .session(let id): "session:\(id)"
            case .newSession: nil
            }
        }

        static func of(key: String) -> Target? {
            if key.hasPrefix("mono:") { return .mono(String(key.dropFirst(5))) }
            if key.hasPrefix("session:") { return .session(String(key.dropFirst(8))) }
            return nil
        }
    }

    /// What was shared, read into memory. No copy stays on disk.
    public internal(set) var content = SharedContent()
    public internal(set) var attachments: [ComposerAttachment] = []
    public private(set) var thumbnails: [String: CGImage] = [:]
    /// Files read so far, of those being read.
    public private(set) var reading: (done: Int, total: Int) = (0, 0)

    public private(set) var phase = Phase.loading
    public var page = Page.main
    public var note = ""
    public private(set) var computers: [ShareComputer] = []
    public private(set) var computerId: String?
    public private(set) var link = Link.none
    public private(set) var workspace: ShareWorkspace?
    public private(set) var target: Target?
    /// The problem of the last try, shown above the message.
    public private(set) var failure: ShareOutcome?
    public private(set) var wake = false

    // The new session's choices.
    public private(set) var projectId: String?
    public private(set) var catalog: ModelCatalog?
    public var harness: String?
    public var modelId: String?
    public var newWorktree = true

    private let backend: any ShareBackend
    private let ledger: any ShareLedger
    private let scratch: ShareScratch
    private var opening = 0
    private var attempt = 0
    /// Held while the answer is not known: only this very request is sent again.
    private var unconfirmed: ShareRequest?
    /// Its command id, held here too: the ledger may not be writable.
    private var unconfirmedCommand: String?
    private var closed = false

    public init(backend: any ShareBackend, ledger: any ShareLedger, scratch: ShareScratch = ShareScratch()) {
        self.backend = backend
        self.ledger = ledger
        self.scratch = scratch
    }

    // MARK: Starting

    /// `read` takes the shared items into `scratch`.
    public func start(read: (ShareScratch) async -> SharedContent) async {
        scratch.sweep()
        let found = await read(scratch)
        load(found)
        scratch.remove()
        guard !closed else { return }
        await loadComputers()
    }

    private func load(_ found: SharedContent) {
        content = found
        reading = (0, found.files.count)
        for file in found.files {
            defer { reading.done += 1 }
            guard let url = file.url, let data = try? Data(contentsOf: url) else { content.unsupported = true; continue }
            attachments.append(ComposerAttachment(id: file.id, name: file.name, mimeType: file.mimeType, data: data))
            if file.isImage { thumbnails[file.id] = Self.thumbnail(data) }
        }
        content.files.removeAll { file in !attachments.contains { $0.id == file.id } }
    }

    private static func thumbnail(_ data: Data) -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: 720]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }

    public func loadComputers() async {
        do {
            let listed = try await backend.computers()
            guard !closed else { return }
            computers = listed
            phase = .compose
            let last = backend.lastChoice.computerId
            let first = listed.first { $0.id == last && $0.online } ?? listed.first { $0.online } ?? listed.first { $0.id == last } ?? listed.first
            if let first { await choose(computer: first.id) }
        } catch ShareError.signedOut {
            phase = .signedOut
        } catch {
            phase = .compose
            link = .failed(error.localizedDescription)
        }
    }

    // MARK: Choosing

    public var computer: ShareComputer? { computers.first { $0.id == computerId } }

    /// Choosing and writing stop while something may have been sent, so that a retry stays the same request.
    public var isFrozen: Bool { phase == .sending || phase == .unknown || phase == .sent }

    public func choose(computer id: String) async {
        guard !isFrozen else { return }
        opening += 1
        let turn = opening
        computerId = id
        // What the last computer listed is not there on this one.
        workspace = nil
        target = nil
        projectId = nil
        catalog = nil
        harness = nil
        modelId = nil
        failure = nil
        wake = false
        link = .connecting
        do {
            let loaded = try await backend.open(id)
            guard turn == opening, !closed else { return }
            workspace = loaded
            link = .open
            if let key = backend.lastChoice.targets[id], let last = Target.of(key: key), exists(last) { target = last }
        } catch ShareError.signedOut {
            guard turn == opening else { return }
            phase = .signedOut
        } catch ShareError.offline {
            guard turn == opening else { return }
            link = .offline
        } catch ShareError.revoked {
            guard turn == opening else { return }
            link = .revoked
        } catch {
            guard turn == opening else { return }
            link = .failed(error.localizedDescription)
        }
    }

    /// Tries the same computer again, keeping the place chosen.
    public func retry() async {
        guard let id = computerId else { return await loadComputers() }
        let kept = target
        await choose(computer: id)
        if computerId == id, let kept, kept == .newSession || exists(kept) { target = kept }
    }

    private func exists(_ target: Target) -> Bool {
        switch target {
        case .mono(let id): workspace?.monos.contains { $0.id == id } == true
        case .session(let id): workspace?.sessions.contains { $0.id == id } == true
        case .newSession: workspace?.projects.isEmpty == false
        }
    }

    public func choose(_ target: Target) {
        guard !isFrozen, exists(target) else { return }
        self.target = target
        failure = nil
        wake = false
        if target == .newSession, projectId == nil, let first = workspace?.projects.first?.id { Task { await choose(project: first) } }
        page = target == .newSession ? .newSession : .main
    }

    public func choose(project id: String) async {
        guard !isFrozen else { return }
        let turn = opening
        projectId = id
        catalog = nil
        harness = nil
        modelId = nil
        newWorktree = project?.branch != nil
        let loaded = try? await backend.catalog(projectId: id)
        guard turn == opening, projectId == id else { return }
        catalog = loaded
    }

    public var project: ProjectSummary? { workspace?.projects.first { $0.id == projectId } }

    /// "Pixel", "Fix flaky login test" or the project of a new session.
    public var targetName: String? {
        switch target {
        case .mono(let id): workspace?.monos.first { $0.id == id }?.name
        case .session(let id): workspace?.sessions.first { $0.id == id }?.title
        case .newSession: project?.name
        case nil: nil
        }
    }

    /// The chosen Mono is busy: it reads this after its turn.
    public var targetIsWorking: Bool {
        switch target {
        case .mono(let id): workspace?.monos.first { $0.id == id }?.activity == .working
        case .session(let id): workspace?.sessions.first { $0.id == id }?.status == .working
        default: false
        }
    }

    public var readOnly: Bool { link == .open && workspace?.canControl == false }

    // MARK: Sending

    /// What a tap on Send would send; `nil` when something is missing.
    public var request: ShareRequest? {
        guard let computerId, link == .open, workspace?.canControl == true, let target, exists(target) else { return nil }
        let text = content.message(note: note)
        guard text.utf8.count <= ShareLimits.maxTextBytes else { return nil }
        let to: ShareRequest.Target
        switch target {
        case .mono(let id), .session(let id):
            guard !text.isEmpty || !attachments.isEmpty else { return nil }
            to = .conversation(target == .mono(id) ? "mono:\(id)" : id, wake: wake)
        case .newSession:
            // A new session needs a first message.
            guard let projectId, !text.isEmpty else { return nil }
            to = .newSession(projectId: projectId, harness: harness, model: modelId, newWorktree: newWorktree)
        }
        return ShareRequest(computerId: computerId, target: to, text: text, attachments: attachments)
    }

    public var canSend: Bool { phase == .compose && request != nil }

    /// Only ever called from a tap on Send, Retry or Wake.
    public func send() async {
        let again = phase == .unknown
        guard let request = again ? unconfirmed : phase == .compose ? request : nil else { return }
        attempt += 1
        let this = attempt
        phase = .sending
        failure = nil
        unconfirmed = request
        let fingerprint = request.fingerprint
        let commandId = (again ? unconfirmedCommand : nil) ?? ledger.commandId(for: fingerprint)
        unconfirmedCommand = commandId
        let outcome = await backend.send(request, commandId: commandId)
        if outcome == .sent {
            ledger.confirmed(fingerprint)
            // True even if the person gave up waiting meanwhile.
            phase = .sent
            unconfirmed = nil
            wake = false
            if let id = computerId { backend.remember(computerId: id, target: target?.key) }
            return
        }
        guard this == attempt, !closed else { return }
        switch outcome {
        case .unknown:
            phase = .unknown
        // The first try may still have arrived: not being able to ask again changes nothing about that.
        case .notSent where again:
            phase = .unknown
            failure = outcome
        case .signedOut:
            phase = .signedOut
            unconfirmed = nil
        default:
            phase = .compose
            unconfirmed = nil
            failure = outcome
        }
        // Starting a billed instance was agreed to for that send only.
        if phase != .unknown { wake = false }
    }

    /// The person agreed to start the stopped cloud instance, which bills.
    public func wakeAndSend() async {
        guard failure == .needsWake, phase == .compose else { return }
        wake = true
        await send()
    }

    /// Stops waiting. What already left may still arrive, so it is not called cancelled.
    public func stopWaiting() {
        guard phase == .sending else { return }
        attempt += 1
        phase = .unknown
    }

    public func cancel() {
        closed = true
        attempt += 1
        scratch.remove()
        backend.close()
    }
}
