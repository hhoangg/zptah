import Combine
import Foundation
import Observation
import UIKit

/// Everything the tab screens show.
@MainActor
@Observable
public final class AppStore {
    public enum Tab: String, CaseIterable, Sendable { case home, sessions, inbox, settings }

    public var computer: Computer {
        // Control or the link is gone: nothing of the vault stays, whatever page is open.
        didSet {
            if oldValue.status == .online, oldValue.canControl, !canAnswerNow { vault.lost(control: computer.status == .online) }
        }
    }
    public var monos: [MonoSummary] = []
    public var sessions: [SessionSummary] = []
    /// The Chief's row on the Monos page; `nil` when it is off or the computer did not say.
    public var chief: MonoSummary?
    public var chiefCommands: ChiefCommands?
    /// Monos left out of the lists, on this phone only.
    public private(set) var hiddenMonos: Set<String> = []
    public var monoSheet: MonoSheet?
    /// The task board of each Mono read so far.
    public var monoBoards: [String: MonoBoard] = [:]
    /// The part of the details page to start at, and the name a new Mono starts with (samples).
    public var monoAnchor: String?
    public var monoDraftName: String?
    public var folders: [SessionFolder] = []
    public var projectList: [ProjectSummary] = []
    public var sessionFilter = SessionFilter()
    public var sessionSheet: SessionSheet?
    /// The row whose Archive and Delete are swiped open.
    public var swipedSession: String?
    /// By project id.
    public var olderSessions: [String: OlderSessions] = [:]
    /// A new session opens as soon as it started. Kept on this phone.
    public var opensNewSession = true
    public var inbox: [InboxItem] = []
    /// The computers of the account, and what is linked to the one shown.
    public var computers: [ComputerCard] = []
    public var peers: [LinkedPeer] = []
    /// What the search opens with (samples).
    public var searchDraft: String?
    /// The computers a new link can be made with. `computers` in the app; a sample shows fewer on the list itself.
    public var linkable: [ComputerCard] = []
    var allComputers: [ComputerCard] { linkable.isEmpty ? computers : linkable }
    /// When the workspace shown was read from the computer.
    public var savedAt: Date?
    /// The computer is connected and did not send its workspace.
    public var loadFailed = false
    /// The account has no computer.
    public var noComputers = false
    public var settings = SettingsSummary()
    /// What the first Home offers to do next.
    public var nextSteps: [NextStep] = []
    @ObservationIgnored public var turnOnNotifications: (() -> Void)?
    /// Set where this phone can ask the computer for Control; it cannot on a real link yet.
    public var controlRequest: ControlRequest?
    public var showsControlRequest = false
    /// True once the first load is done: until then an empty list means "not known yet", not "nothing".
    public var loaded = false
    /// Whether the computer can keep an approval for the rest of the session. No computer can today.
    public var supportsAlwaysAllow = false
    /// False when the computer's "Remote approvals" toggle is off: nothing can be answered from here.
    public var remoteApprovals = true
    /// False when the computer takes no answers to browser cards from here. Other requests follow `remoteApprovals`.
    public var browserApprovals = true
    /// What happened to the last answer of a request, by `key`.
    public var answerStates: [String: AnswerState] = [:]
    /// Requests the computer answered `needs_desktop` to, by `key`: Allow stays off for them.
    public private(set) var needsDesktop: Set<String> = []
    /// A plan waiting for a go. No computer sends one yet.
    public var plan: PlanRequest?
    /// Where to read what was answered, below an empty Inbox. Only what this app can open is listed.
    public var lookBack: [LookBack] = []
    /// The sample app draws the states of a screen side by side, as the design does.
    public var showsStateGallery = false

    public struct LookBack: Hashable, Sendable {
        public var icon: String
        public var title: String
        public var subtitle: String
        public init(icon: String, title: String, subtitle: String) {
            self.icon = icon
            self.title = title
            self.subtitle = subtitle
        }
    }

    public var tab: Tab = .home {
        didSet { if tab != .inbox { answeredNotice = nil } }
    }
    /// A notification was opened and its request is not waiting any more (S227).
    public var answeredNotice: String?
    /// The chat to open with the keyboard up (Reply on a Live Activity).
    @ObservationIgnored public var keyboardChat: ChatRef?
    /// What "Try again" does on the page that could not open (S228); `nil` when nothing can be tried again.
    public var retryPage: (() -> Void)?
    public var path: [Route] = [] {
        didSet {
            closeLeftChats()
            vaultPathChanged(from: oldValue)
        }
    }
    public var toast: String?
    /// The mark of a toast that has its own, by its words.
    var toastMark: (text: String, icon: IconName)?
    /// The toast that reports something done, which gets a check.
    public var succeeded: String?

    /// The time the ages are counted from. Samples fix it.
    public var clock: () -> Date = { Date() }

    @ObservationIgnored public var backend: (any Backend)?
    /// The chats that pages on `path` opened, each with the place of its page.
    @ObservationIgnored private var openChats: [OpenedChat] = []
    private struct OpenedChat { let depth: Int; let page: Route?; let chat: ChatStore }
    @ObservationIgnored public var marks = LocalMarks()
    /// What the vault pages hold, and the rules for clearing it.
    @ObservationIgnored public let vault = VaultState()
    /// A "New session" whose answer was lost, kept whole: trying again repeats exactly it.
    public var unconfirmedStart: NewSessionDraft? { get { shelf.unconfirmedStart } set { shelf.unconfirmedStart = newValue } }

    /// Whether starting `draft` could make a second session beside one that may exist.
    public func mayStartAnother(_ draft: NewSessionDraft) -> Bool { unconfirmedStart != nil && unconfirmedStart != draft }

    /// One start. Until the computer answers it may have happened, also for a page opened meanwhile.
    public func startSession(_ draft: NewSessionDraft) async throws -> ChatRef? {
        guard let backend = sessionsBackend else { throw BackendError("Sessions cannot be started now") }
        let earlier = unconfirmedStart
        unconfirmedStart = draft
        do {
            let chat = try await backend.start(draft)
            unconfirmedStart = nil
            return chat
        } catch let lost as SendRefused where lost.code == "timeout" {
            throw lost
        } catch {
            unconfirmedStart = earlier
            throw error
        }
    }

    /// What the account and phone pages hold.
    @ObservationIgnored public let account = AccountState()
    /// What the project pages (files, changes, git) hold.
    @ObservationIgnored public let project = ProjectState()
    /// Words a page put into a chat's message box ("Ask Pixel to fix it").
    public var drafts: [ChatRef: String] = [:]
    /// The words waiting for this chat. The title may differ between the page that left them and this one.
    public func takeDraft(for chat: ChatRef) -> String? {
        guard let key = drafts.keys.first(where: { $0.kind == chat.kind && $0.id == chat.id }) else { return nil }
        return drafts.removeValue(forKey: key)
    }
    /// The app keeps one for each computer, so switching computers loses no words.
    @ObservationIgnored public var shelf = WritingShelf()

    /// The name of the chat now: the page was opened with a name that a rename since has made old.
    public func title(of ref: ChatRef) -> String {
        let now = ref.kind == .session ? sessions.first { $0.id == ref.id }?.title : mono(ref.id)?.name
        return now.flatMap { $0.isEmpty ? nil : $0 } ?? ref.title
    }

    /// A page of `ref`, with what was left unsent there.
    public func page(of ref: ChatRef) -> ChatStore { ChatStore(ref, writing: shelf.writing(ref)) }
    public let computerSettings = ComputerSettingsState()
    public let terminal = TerminalState()
    public let cloud = CloudPageState()
    /// Approvals on their way to the computer, so a second tap does nothing.
    private(set) var answering: Set<String> = []

    public init(computer: Computer) {
        self.computer = computer
        hiddenMonos = marks.hiddenMonos
        // Here and not in a view, so it holds whatever is on screen.
        lifecycle = [
            NotificationCenter.default.publisher(for: UIApplication.willResignActiveNotification)
                .sink { [weak self] _ in MainActor.assumeIsolated { self?.vault.resignedActive() } },
            NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)
                .sink { [weak self] _ in MainActor.assumeIsolated { self?.vault.enteredBackground() } },
        ]
    }

    @ObservationIgnored private var lifecycle: [AnyCancellable] = []

    /// A value is shown only while its page is on top; a form keeps what was typed only while its page is in the path,
    /// and keeps the value only while nothing covers it.
    private func vaultPathChanged(from old: [Route]) {
        if case .vault(.entry)? = old.last, path.last != old.last { vault.leftEntry() }
        guard old.contains(where: \.isVaultForm) else { return }
        if !path.contains(where: \.isVaultForm) {
            vault.endForm()
        } else if path.last?.isVaultForm != true {
            vault.coverForm()
        }
    }

    var shownMonos: [MonoSummary] { monos.filter { !hiddenMonos.contains($0.id) } }

    public func setHidden(_ hidden: Bool, mono id: String) {
        if hidden { hiddenMonos.insert(id) } else { hiddenMonos.remove(id) }
        marks.hiddenMonos = hiddenMonos
    }

    func markRead(_ chat: ChatRef) {
        marks.setUnread(false, chat)
        if let at = monos.firstIndex(where: { $0.chat.kind == chat.kind && $0.id == chat.id }), case .unread = monos[at].activity { monos[at].activity = .idle }
    }

    public enum NextStep: Hashable, Sendable { case notifications, selection }

    public struct ControlRequest: Hashable, Sendable {
        /// This phone's fingerprint, as the computer shows it.
        public var fingerprint: String
        public init(fingerprint: String) { self.fingerprint = fingerprint }
    }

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
        case vault(VaultRoute)
        case files(FilesRoute)
        case changes(ChangesRoute)
        case terminal(TerminalRoute)
        case cloud(CloudRoute)
        case computerSettings(ComputerSettingsRoute)
        case preferences(PreferencesRoute)
        /// Designed, not built yet: a later phase adds the page.
        case upcoming(String)
    }

    var badge: String? { Format.badge(inbox.count) }
    var selectionBackend: (any SelectionBackend)? { backend as? any SelectionBackend }
    var computersBackend: (any ComputersBackend)? { backend as? any ComputersBackend }
    var projects: [String] { Array(Set(sessions.map(\.project) + projectList.map(\.name))).sorted() }

    /// Why nothing about a session can be changed from here.
    var sessionsBackend: (any SessionsBackend)? { backend as? any SessionsBackend }

    /// Runs one change to the session list and says how it went.
    func change(_ done: String, _ action: @escaping (any SessionsBackend) async throws -> Void) {
        guard canAnswerNow, let backend = sessionsBackend else { toast = "\(computer.name) cannot be changed from here now"; return }
        Task {
            do {
                try await action(backend)
                succeeded = done
                toast = done
            } catch {
                toast = error.localizedDescription
            }
        }
    }

    func open(_ page: SettingsPage) {
        path.append(settingsRoute(page.title))
    }

    /// The page `page` came on screen and shows `chat`. It stays connected under the pages opened on top, and is closed
    /// when its own page leaves the path, also when the same chat is still open on another page.
    func connect(_ chat: ChatStore, on page: Route) {
        if !openChats.contains(where: { $0.chat === chat }) {
            let place = path.lastIndex(of: page)
            openChats.append(OpenedChat(depth: place.map { $0 + 1 } ?? path.count, page: place == nil ? path.last : page, chat: chat))
        }
        backend?.open(chat)
    }

    private func closeLeftChats() {
        let left = openChats.filter { opened in opened.depth > path.count || (opened.depth > 0 && path[opened.depth - 1] != opened.page) }
        guard !left.isEmpty else { return }
        openChats.removeAll { opened in left.contains { $0.chat === opened.chat } }
        for opened in left { backend?.close(opened.chat) }
    }

    /// Where a notification or a Live Activity leads (S225). What it names comes from outside the app: it is only ever
    /// one of these places, and a chat the computer does not have shows as not available.
    public enum Destination: Hashable, Sendable {
        case chat(ChatRef)
        case reply(ChatRef)
        case approval(ChatRef, id: String?)
        case browser(ChatRef, id: String)
        case question(ChatRef)
        case notificationSettings
    }

    public func go(to destination: Destination) {
        answeredNotice = nil
        // The computer's list is here and current, and this session is not waiting any more.
        let settled = { (chat: ChatRef) in
            chat.kind == .session && self.loaded && self.computer.status == .online && !self.inbox.contains { $0.chat.id == chat.id }
        }
        switch destination {
        case .chat(let chat):
            path = [.chat(chat)]
        case .reply(let chat):
            keyboardChat = chat
            path = [.chat(chat)]
        case .approval(let chat, _) where settled(chat), .question(let chat) where settled(chat):
            path = []
            tab = .inbox
            answeredNotice = "It was answered or ended on \(computer.name)."
        case .approval(let chat, let id):
            // With approvals off the chat says where to answer (S226).
            path = remoteApprovals ? [.chat(chat), .approvals(.request(chat, id: id))] : [.chat(chat)]
        case .browser(let chat, let id):
            path = [.chat(chat), .approvals(.browser(chat, id: id))]
        case .question(let chat):
            path = [.chat(chat), .approvals(.question(chat))]
        case .notificationSettings:
            path = [.preferences(.notifications)]
        }
    }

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

    public func mono(_ id: String) -> MonoSummary? { monos.first { $0.id == id } }

    var canAnswerNow: Bool { computer.canControl && computer.status == .online }

    /// The computer reuses request ids, so what is remembered about one includes what it asked.
    static func key(_ request: ApprovalRequest) -> String { [request.chat.id, request.id, request.title, request.detail].joined(separator: "\u{0}") }
    static func key(_ card: BrowserApproval) -> String { [card.chat.id, card.id, card.headline].joined(separator: "\u{0}") }

    func state(_ request: ApprovalRequest) -> AnswerState? { answerStates[Self.key(request)] }
    func state(_ card: BrowserApproval) -> AnswerState? { answerStates[Self.key(card)] }

    /// The request with what the computer said about it since.
    func resolved(_ request: ApprovalRequest) -> ApprovalRequest {
        var request = request
        if needsDesktop.contains(Self.key(request)) { request.needsDesktop = true }
        return request
    }

    func resolved(_ card: BrowserApproval) -> BrowserApproval {
        var card = card
        if needsDesktop.contains(Self.key(card)) { card.needsDesktop = true }
        return card
    }

    func answers(for request: ApprovalRequest) -> [ApprovalPolicy.Answer] {
        guard remoteApprovals else { return [] }
        return ApprovalPolicy.answers(for: resolved(request), canControl: canAnswerNow, supportsAlwaysAllow: supportsAlwaysAllow)
    }

    func answers(for card: BrowserApproval) -> [ApprovalPolicy.BrowserAnswer] {
        ApprovalPolicy.answers(for: resolved(card), canControl: canAnswerNow, remoteApprovals: remoteApprovals && browserApprovals)
    }

    /// The computer listed the request again, so an answer that could not be confirmed did not reach it.
    public func stillWaits(_ request: ApprovalRequest) { unlock(Self.key(request)) }
    public func stillWaits(_ card: BrowserApproval) { unlock(Self.key(card)) }
    private func unlock(_ id: String) { if answerStates[id] == .unconfirmed { answerStates[id] = nil } }

    func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async {
        // The buttons follow the policy; checked again here so nothing else can get around it.
        guard answers(for: request).contains(answer), let backend else { return }
        await deliver(Self.key(request), denies: answer == .deny) { try await backend.answer(request, with: answer) }
    }

    func answer(_ card: BrowserApproval, with answer: ApprovalPolicy.BrowserAnswer) async {
        guard answers(for: card).contains(answer), let backend = backend as? any ApprovalsBackend else { return }
        await deliver(Self.key(card), denies: answer == .deny) { try await backend.answer(card, with: answer) }
    }

    private func deliver(_ id: String, denies: Bool, _ send: () async throws -> Void) async {
        guard answering.insert(id).inserted else { return }
        defer { answering.remove(id) }
        answerStates[id] = .sent
        do {
            try await send()
            answerStates[id] = nil
            let done = denies ? "Denied" : "Answer sent"
            succeeded = done
            toast = done
        } catch let refused as SendRefused {
            switch refused.code {
            case "needs_desktop":
                needsDesktop.insert(id)
                answerStates[id] = .needsDesktop
            case "not_pending", "not_found": answerStates[id] = .gone
            case "read_only": answerStates[id] = .readOnly
            case "timeout":
                answerStates[id] = .unconfirmed
                toast = refused.message
            default:
                answerStates[id] = nil
                toast = refused.message
            }
        } catch let error as BackendError {
            answerStates[id] = nil
            toast = error.localizedDescription
        } catch {
            // The answer may have arrived: say so instead of offering to send it again as if it had not.
            answerStates[id] = .unconfirmed
            toast = error.localizedDescription
        }
    }
}

/// What the user has typed or picked for one chat and not sent. It outlives the page, so leaving a chat loses
/// nothing, and a message still on its way is known to the page that is opened next.
@MainActor
@Observable
public final class Writing {
    var draft = ""
    var replyTo: String?
    var attachments: [ComposerAttachment] = []
    var unsent: UnsentMessage?
    var question: QuestionDraft?
    var sending = false
    /// A message that went along with the start of a cloud instance and is not in the chat yet.
    var waking: WakingMessage?
    public init() {}
}

/// The unsent words of every chat of one computer.
@MainActor
@Observable
public final class WritingShelf {
    @ObservationIgnored private var chats: [ChatRef: Writing] = [:]
    var unconfirmedStart: NewSessionDraft?
    public init() {}

    func writing(_ ref: ChatRef) -> Writing {
        // The title of a chat can change while its words wait.
        let key = ChatRef(ref.kind, id: ref.id, title: "")
        if let held = chats[key] { return held }
        let new = Writing()
        chats[key] = new
        return new
    }
}

/// One open chat.
@MainActor
@Observable
public final class ChatStore: Identifiable {
    /// One per opened page, never used again. An address would be, once this object is gone.
    public nonisolated let id = UUID()
    public nonisolated let ref: ChatRef
    public var items: [ChatItem] = []
    /// The computer said there is nothing in this chat yet.
    public var isNew = false
    /// "Working · storefront"
    public var subtitle: String?
    public var isWorking = false
    public var error: String?
    /// The computer will not show this conversation, and why.
    public var unavailable: Unavailable?

    public enum Unavailable: Hashable, Sendable { case notAvailable, notSelected }
    /// Opens at the first message instead of the last one.
    public var opensAtTop = false
    /// What the user has not sent yet; the same for every page of this chat.
    let writing: Writing
    public var draft: String { get { writing.draft } set { writing.draft = newValue } }
    private(set) var sending: Bool { get { writing.sending } set { writing.sending = newValue } }
    public var sheet: ChatSheet?
    /// There are turns before the first one shown.
    public var hasOlder = false
    public var loadingOlder = false
    /// The message being replied to.
    public var replyTo: String? { get { writing.replyTo } set { writing.replyTo = newValue } }
    /// Too many taps reached the computer at once; goes away by itself.
    public var throttled = false
    /// The latest message is further down although the list did not scroll there yet.
    public var jumpVisible = false
    /// The model, access and context of a session, under its last message.
    public var chips: SessionChips?
    /// This phone's reactions, by item.
    public var reactions: [String: String] = [:]

    /// Where the user is in the pending question.
    public var questionDraft: QuestionDraft? { get { writing.question } set { writing.question = newValue } }
    /// The last answer to a question did not reach the computer.
    public var answerFailed = false
    /// The failed answer got no reply: the computer may have it.
    public var answerUnconfirmed = false

    /// Files waiting to go with the next message.
    public var attachments: [ComposerAttachment] { get { writing.attachments } set { writing.attachments = newValue } }
    /// What could not be added, until the next try.
    public var notices: [ComposerNotice] = []
    /// A short word about the last thing added ("Photo scaled to 2048 px").
    public var info: String?
    /// Held until the turn ends. No computer sends this yet.
    public var queued: [QueuedMessage] = []
    public var unsent: UnsentMessage? { get { writing.unsent } set { writing.unsent = newValue } }
    public var usageLimit: UsageLimit?
    /// The models, accounts and access modes of this chat; `nil` until the computer told.
    public var catalog: ModelCatalog?
    /// Usage of the accounts, by account id.
    public var usage: [String: AccountUsage] = [:]
    public var context: ContextUse?
    /// "Docker sandbox", for a chat that runs in the cloud.
    public var cloudInstance: String?
    public var cloudPrice: String?
    public var cloud: SessionCloud?
    /// A message of this chat was sent along with a start: it goes on when the instance is ready.
    public var wakeSent = false
    public var moveBack: MoveBack?
    /// A move to the cloud was asked and the computer says nothing more about it.
    public var moveAsked = false
    /// The design's side-by-side states, in the sample app only.
    public enum CloudGallery: Sendable { case bars, refusals, stopRequested }
    public var cloudGallery: CloudGallery?
    public var dictation: DictationState?
    /// "draft" or "btw": the next message goes as that command.
    public var armed: String?
    /// Opens the keyboard when the chat appears.
    public var wantsKeyboard = false

    public init(_ ref: ChatRef, writing: Writing? = nil) {
        self.ref = ref
        self.writing = writing ?? Writing()
        wakeSent = self.writing.waking != nil
    }

    public func add(_ files: [ComposerAttachment]) {
        let result = AttachmentRules.add(files, to: attachments)
        attachments = result.attachments
        notices = result.notices
    }

    /// Words that come from elsewhere (a queued message, a report) go after what is already typed.
    func put(_ text: String) {
        let typed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        if typed.isEmpty { draft = text } else if typed != text.trimmingCharacters(in: .whitespacesAndNewlines) { draft += "\n\n" + text }
    }

    /// Words another page left for this chat. `true` when there were some.
    func takeDraft(of store: AppStore) -> Bool {
        guard let text = store.takeDraft(for: ref) else { return false }
        put(text)
        return true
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
        await deliver(Self.message(sent, replyingTo: quoted), files, wake: false, command: armed, with: backend, computer: computer, taken: taken)
    }

    /// One try. `taken` runs when the message has left the box: delivered, or kept as unsent.
    /// `true` when it arrived, `false` when it did not, `nil` when that is not known.
    @discardableResult
    func deliver(_ text: String, _ files: [ComposerAttachment], wake: Bool, command: String? = nil, with backend: any Backend, computer: String, taken: () -> Void = {}) async -> Bool? {
        guard !sending else { return false }
        // An earlier try of this same message, and what the chat held when it was first sent.
        let earlier = unsent.flatMap { $0.text == text && $0.attachments == files && $0.command == command ? $0 : nil }
        let before = earlier.map(\.before) ?? sentBefore
        sending = true
        defer { sending = false }
        notices = []
        info = nil
        do {
            if let command, let composer = backend as? any ComposerBackend {
                guard files.isEmpty else { throw BackendError("Remove the files to save a draft or ask a side question") }
                info = try await composer.run(command, enabled: nil, text: text, in: self) ?? (command == "draft" ? "Draft saved" : "The answer opens on the computer")
                if armed == command { armed = nil }
            } else if files.isEmpty, !wake {
                try await backend.send(text, to: self)
            } else if let composer = backend as? any ComposerBackend {
                try await composer.send(OutgoingMessage(text: text, attachments: files, wake: wake), to: self)
            } else {
                throw BackendError("This computer cannot take attachments")
            }
            taken()
            // Only this one: a message still waiting is not dropped because another went.
            if earlier != nil { unsent = nil }
            if wake, command == nil {
                writing.waking = WakingMessage(text: text, attachments: files, since: Date(), before: before)
                wakeSent = true
            }
            error = nil
            return true
        } catch let refused as SendRefused {
            error = nil
            if refused.code == "wake_required", !wake {
                sheet = .wake(WakeRequest(action: .send(text: text, attachments: files), instance: cloudInstance ?? "Cloud instance", price: cloudPrice))
            } else {
                taken()
                var held = UnsentMessage(text: text, attachments: files, problems: [.of(refused.code, computer: computer, message: refused.message)])
                held.wake = wake
                held.command = command
                held.lost = refused.code == "timeout" || earlier?.lost == true
                held.kept = earlier?.kept == true
                held.doubt = earlier?.doubt == true
                held.before = before
                keep(held)
            }
            return refused.code == "timeout" ? nil : false
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }

    /// The entries whose button already sent a message ("Try again", a choice).
    private(set) var repliedTo: Set<String> = []

    /// Sends what a button of `item` stands for, once; again only after it failed.
    func reply(_ text: String, to item: String, with backend: any Backend) async {
        guard !sending, repliedTo.insert(item).inserted else { return }
        sending = true
        defer { sending = false }
        do {
            try await backend.send(text, to: self)
            error = nil
        } catch {
            repliedTo.remove(item)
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
