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

    /// Files waiting to go with the next message.
    public var attachments: [ComposerAttachment] = []
    /// What could not be added, until the next try.
    public var notices: [ComposerNotice] = []
    /// A short word about the last thing added ("Photo scaled to 2048 px").
    public var info: String?
    /// Held until the turn ends. No computer sends this yet.
    public var queued: [QueuedMessage] = []
    public var unsent: UnsentMessage?
    public var usageLimit: UsageLimit?
    /// The models, accounts and access modes of this chat; `nil` until the computer told.
    public var catalog: ModelCatalog?
    /// Usage of the accounts, by account id.
    public var usage: [String: AccountUsage] = [:]
    public var context: ContextUse?
    /// "Docker sandbox", for a chat that runs in the cloud.
    public var cloudInstance: String?
    public var cloudPrice: String?
    public var dictation: DictationState?
    /// "draft" or "btw": the next message goes as that command.
    public var armed: String?
    /// Opens the keyboard when the chat appears.
    public var wantsKeyboard = false

    public init(_ ref: ChatRef) { self.ref = ref }

    public func add(_ files: [ComposerAttachment]) {
        let result = AttachmentRules.add(files, to: attachments)
        attachments = result.attachments
        notices = result.notices
    }

    public func note(_ notice: ComposerNotice) {
        notices.removeAll { $0.id == notice.id }
        notices.append(notice)
    }

    var canSend: Bool { !sending && (!attachments.isEmpty || !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty) }

    /// Sends the draft. It is cleared only once the computer has it, and only if the user has not typed on. A refused
    /// message is kept as `unsent`; one that would wake a cloud instance asks first.
    func send(with backend: any Backend, computer: String = "The computer") async {
        guard canSend else { return }
        let sent = draft
        let quoted = replyTo
        let files = attachments
        let taken = {
            if self.draft == sent { self.draft = "" }
            if self.replyTo == quoted { self.replyTo = nil }
            self.attachments.removeAll { file in files.contains { $0.id == file.id } }
        }
        await deliver(Self.message(sent, replyingTo: quoted), files, wake: false, with: backend, computer: computer, taken: taken)
    }

    /// One try. `taken` runs when the message has left the box: delivered, or kept as unsent.
    func deliver(_ text: String, _ files: [ComposerAttachment], wake: Bool, with backend: any Backend, computer: String, taken: () -> Void = {}) async {
        guard !sending else { return }
        sending = true
        defer { sending = false }
        notices = []
        info = nil
        do {
            if let command = armed, let composer = backend as? any ComposerBackend {
                guard files.isEmpty else { throw BackendError("Remove the files to save a draft or ask a side question") }
                info = try await composer.run(command, enabled: nil, text: text, in: self) ?? (command == "draft" ? "Draft saved" : "The answer opens on the computer")
                armed = nil
            } else if files.isEmpty, !wake {
                try await backend.send(text, to: self)
            } else if let composer = backend as? any ComposerBackend {
                try await composer.send(OutgoingMessage(text: text, attachments: files, wake: wake), to: self)
            } else {
                throw BackendError("This computer cannot take attachments")
            }
            taken()
            unsent = nil
            error = nil
        } catch let refused as SendRefused {
            error = nil
            if refused.code == "wake_required", !wake {
                sheet = .wake(WakeRequest(action: .send(text: text, attachments: files), instance: cloudInstance ?? "Cloud instance", price: cloudPrice))
            } else {
                taken()
                unsent = UnsentMessage(text: text, attachments: files, problems: [.of(refused.code, computer: computer, message: refused.message)])
            }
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
