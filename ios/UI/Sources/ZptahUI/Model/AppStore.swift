import Foundation
import Observation

/// Everything the tab screens show.
@MainActor
@Observable
public final class AppStore {
    public enum Tab: String, CaseIterable, Sendable { case home, sessions, inbox, settings }

    public var computer: Computer
    public var monos: [MonoSummary] = []
    public var sessions: [SessionSummary] = []
    public var folders: [SessionFolder] = []
    public var inbox: [InboxItem] = []
    public var settings = SettingsSummary()
    /// True once the first load is done: until then an empty list means "not known yet", not "nothing".
    public var loaded = false
    /// Whether the computer can keep an approval for the rest of the session. No computer can today.
    public var supportsAlwaysAllow = false

    public var tab: Tab = .home
    public var path: [Route] = []
    public var toast: String?

    /// The time the ages are counted from. Samples fix it.
    public var clock: () -> Date = { Date() }

    @ObservationIgnored public var backend: (any Backend)?
    /// Approvals on their way to the computer, so a second tap does nothing.
    private(set) var answering: Set<String> = []

    public init(computer: Computer) { self.computer = computer }

    /// Pages that open on top of the tabs.
    public enum Route: Hashable, Sendable {
        case chat(ChatRef)
        // One case per area of the plan; its pages are listed in `Screens/<Area>/<Area>Route.swift`.
        case account(SignInRoute)
        case pairing(PairingRoute)
        case computers(ComputersRoute)
        case transcript(TranscriptRoute)
        case monos(MonosRoute)
        case chief(ChiefRoute)
        case approvals(ApprovalsRoute)
        case sessions(SessionsRoute)
        /// Designed, not built yet: a later phase adds the page.
        case upcoming(String)
    }

    var badge: String? { Format.badge(inbox.count) }
    var projects: [String] { Array(Set(sessions.map(\.project))).sorted() }

    public func open(_ chat: ChatRef) { path.append(.chat(chat)) }

    func mono(_ id: String) -> MonoSummary? { monos.first { $0.id == id } }

    func answers(for request: ApprovalRequest) -> [ApprovalPolicy.Answer] {
        ApprovalPolicy.answers(for: request, canControl: computer.canControl && computer.status == .online, supportsAlwaysAllow: supportsAlwaysAllow)
    }

    func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async {
        // The buttons follow the policy; checked again here so nothing else can get around it.
        guard answers(for: request).contains(answer), let backend, answering.insert(request.id).inserted else { return }
        defer { answering.remove(request.id) }
        do {
            try await backend.answer(request, with: answer)
            toast = answer == .deny ? "Denied" : "Answer sent"
        } catch {
            toast = error.localizedDescription
        }
    }
}

/// One open chat.
@MainActor
@Observable
public final class ChatStore: Identifiable {
    public nonisolated let ref: ChatRef
    public var items: [ChatItem] = []
    /// "Working · storefront"
    public var subtitle: String?
    public var isWorking = false
    public var error: String?
    /// Opens at the first message instead of the last one.
    public var opensAtTop = false
    var draft = ""
    private(set) var sending = false

    public init(_ ref: ChatRef) { self.ref = ref }

    var canSend: Bool { !sending && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// Sends the draft. It is cleared only once the computer has it, and only if the user has not typed on.
    func send(with backend: any Backend) async {
        guard canSend else { return }
        let sent = draft
        sending = true
        defer { sending = false }
        do {
            try await backend.send(sent.trimmingCharacters(in: .whitespacesAndNewlines), to: self)
            if draft == sent { draft = "" }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    func run(_ action: () async throws -> Void) async {
        do { try await action(); error = nil } catch { self.error = error.localizedDescription }
    }
}
