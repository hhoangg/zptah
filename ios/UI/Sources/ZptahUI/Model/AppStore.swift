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
    @ObservationIgnored public var marks = LocalMarks()
    /// Words a page put into a chat's message box ("Ask Pixel to fix it").
    public var drafts: [ChatRef: String] = [:]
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

    public func open(_ chat: ChatRef) {
        marks.setUnread(false, chat)
        path.append(.chat(chat))
    }

    /// Shows a Mono as unread on this phone until it is opened again.
    func markUnread(_ chat: ChatRef) {
        marks.setUnread(true, chat)
        if let at = monos.firstIndex(where: { $0.chat.kind == chat.kind && $0.id == chat.id }) { monos[at].activity = .unread(1) }
    }

    /// Goes back to the chat under the pages that are open, with `text` in its box.
    func reply(_ text: String, in chat: ChatRef) {
        drafts[chat] = text
        if let at = path.lastIndex(of: .chat(chat)) { path.removeSubrange((at + 1)...) }
    }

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
    public var draft = ""
    private(set) var sending = false
    public var sheet: ChatSheet?
    /// There are turns before the first one shown.
    public var hasOlder = false
    public var loadingOlder = false
    /// The message being replied to.
    public var replyTo: String?
    /// Too many taps reached the computer at once; goes away by itself.
    public var throttled = false
    /// The latest message is further down although the list did not scroll there yet.
    public var jumpVisible = false
    /// The model, access and context of a session, under its last message.
    public var chips: SessionChips?
    /// This phone's reactions, by item.
    public var reactions: [String: String] = [:]

    public init(_ ref: ChatRef) { self.ref = ref }

    var canSend: Bool { !sending && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    /// Sends the draft. It is cleared only once the computer has it, and only if the user has not typed on.
    func send(with backend: any Backend) async {
        guard canSend else { return }
        let sent = draft
        let quoted = replyTo
        sending = true
        defer { sending = false }
        do {
            try await backend.send(Self.message(sent, replyingTo: quoted), to: self)
            if draft == sent { draft = "" }
            if replyTo == quoted { replyTo = nil }
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// The quoted words above the answer, as the web app sends a reply.
    static func message(_ text: String, replyingTo quoted: String?) -> String {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let quoted else { return text }
        let short = quoted.count > 280 ? String(quoted.prefix(280)) + "…" : quoted
        return short.split(separator: "\n", omittingEmptySubsequences: false).map { "> \($0)" }.joined(separator: "\n") + "\n\n" + text
    }

    func run(_ action: () async throws -> Void) async {
        do { try await action(); error = nil } catch { self.error = error.localizedDescription }
    }
}
