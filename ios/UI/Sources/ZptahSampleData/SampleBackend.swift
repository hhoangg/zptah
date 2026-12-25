#if !DEBUG
#error("Sample data must not be built for release. Only the ZptahSample app and the tests use it, in Debug.")
#endif

import Foundation
import ZptahUI

/// A computer that does not exist, for previews, screenshots and tests. It answers like the real one: an answered
/// request leaves the Inbox, a sent message appears in the chat and gets a reply.
@MainActor
public final class SampleBackend: Backend {
    /// `homeFrame` is `full` with the sessions of the design's Home (S01).
    public enum Scenario: String, CaseIterable, Sendable { case full, homeFrame, empty, loading, offline, readOnly }

    /// The moment every sample is told from: 23 December 2026, 9:41.
    public static let now = Calendar.current.date(from: DateComponents(year: 2026, month: 12, day: 23, hour: 9, minute: 41))!

    public let store: AppStore
    private let scenario: Scenario
    private let chatsOpenAtTop: Bool
    /// How long an answer takes. Tests use zero.
    private let delay: Duration
    private var chats: [ChatRef: ChatStore] = [:]
    var openChats: [ChatStore] { Array(chats.values) }
    /// What a chat shows when a design screen asks for a particular state.
    var setups: [ChatRef: (ChatStore) -> Void] = [:]
    var sessionOptions = SessionOptions.plain
    /// The screen being shown, such as "s164".
    var screen: String?
    /// S172.
    var chiefIsOff = false
    /// The names and looks saved in this run, by computer id.
    var looks: [String: ComputerLook] = [:]
    var vaultStored = Samples.vault
    /// The values saved here; the invented entries reveal `Samples.vaultValue`.
    var vaultValues: [String: VaultSecret] = [:]
    /// The samples draw the screens of a phone that has a passkey; the released app has none yet.
    public var vaultHasPasskey = true
    var delayForVault: Duration { delay }
    var sampleChanges = Samples.changes
    lazy var sampleWidgets = Self.designWidgets
    var sampleGit = Samples.git
    /// What each Git action was sent with.
    var sampleExpected: [GitExpectation?] = []
    var sampleProfile = Samples.profile
    var samplePasskeys = Samples.passkeys
    var sampleClients = Samples.clients
    var sampleInvites = Samples.invites
    var sampleAlerts = Samples.alerts
    var sampleStays = true
    /// The computer takes the request and does not archive, as it does with a shared instance.
    var sampleArchiveRefused = false
    /// Sign-ins the server does not end.
    /// Tests: changes fail as with no network.
    public var sampleUnreachable = false
    var sampleStuckClients: Set<String> = []
    var cloudReads = 0
    /// Lists answered first, in order; `sampleCloud` after them.
    var sampleCloudAnswers: [CloudList] = []
    var sampleCloudFailure: String?
    /// The computer takes this long over its list.
    var sampleCloudTakes = Duration.zero
    /// For the UI tests: until when the computer is still loading, and whether the instances are found stopped.
    public var sampleCloudLoadingUntil: Date?
    public var sampleCloudStoppedElsewhere = false
    /// The answers to "New session" are lost, or refused.
    public var sampleStartLost = false
    var sampleStartRefused: String?
    var sampleSelection = PhoneSelection.sample
    var sampleCloud = CloudList(instances: [
        CloudInstance(kind: "sandbox", instance: "notes", name: "sandbox-notes", state: .available, lastUsedAt: Samples.ago(minutes: 5),
                      sessions: [.init(id: "sample-notes", title: "Write release notes", busy: true)], pricePerHour: 0.36),
        CloudInstance(kind: "codespace", instance: "orders", name: "codespace-orders", state: .starting, lastUsedAt: Samples.ago(minutes: 0),
                      sessions: [.init(id: "sample-orders", title: "Import old orders")], pricePerHour: 0.18),
        CloudInstance(kind: "sandbox", instance: "old", name: "sandbox-old", state: .stopped, lastUsedAt: Samples.ago(minutes: 60 * 24 * 3),
                      sessions: [.init(id: "sample-old", title: "Old notes")], pricePerHour: 0.36),
    ])
    var sampleCloudSettings = CloudSettingsInfo(
        github: "sample-user", copySetup: true, copyInstructions: true,
        accounts: [.init(id: "team", name: "demo-team", note: "Works, expires Mar 1. Used by 2"), .init(id: "old", name: "demo-old", note: "Token expired. Not used", works: false)],
        projects: [.init(id: "storefront", name: "storefront", backend: "sandbox", branch: "main", account: "team"),
                   .init(id: "infra", name: "infra", backend: "codespace", branch: "main", account: "team")]
    )
    var sampleDevices = DeviceList(devices: [
        DeviceAccess(id: "tablet", name: "Tablet browser", fingerprint: "71be 0a4d c8f3", access: .waiting),
        DeviceAccess(id: "phone", name: "This phone", fingerprint: "9c41 e07d 52ba", access: .control, form: .phone, current: true),
        DeviceAccess(id: "laptop", name: "Work laptop browser", fingerprint: "4be2 90ac 17d5", access: .read, form: .laptop, lastUsed: Samples.ago(minutes: 120)),
    ], webTerminal: true)
    public private(set) var sent: [String] = []
    /// What was taken back from the list of allowed actions.
    var revoked: Set<String> = []
    public var confirmOnOpen: String?

    /// `chatsOpenAtTop` shows a chat from its first message, as the design does.
    public init(_ scenario: Scenario = .full, chatsOpenAtTop: Bool = false, delay: Duration = .milliseconds(400)) {
        self.scenario = scenario
        self.chatsOpenAtTop = chatsOpenAtTop
        self.delay = delay
        store = AppStore(computer: Computer(name: "Studio Mac", status: scenario == .offline ? .offline : .online, canControl: scenario != .readOnly))
        store.clock = { Self.now }
        store.marks = LocalMarks(defaults: nil)
        store.supportsAlwaysAllow = true
        // Photos of the samples are never written.
        ChatBackgrounds.shared.folder = nil
        Look.shared.theme = .classic
        Look.shared.accent = nil
        Look.shared.monosOnly = false
        SessionDefault.clear()
        store.backend = self
        if scenario != .loading { load() }
    }

    private func load() {
        store.loaded = true
        guard scenario != .empty else { return }
        store.monos = Samples.monos
        store.sessions = scenario == .homeFrame ? Samples.homeSessions : Samples.sessions
        store.folders = scenario == .homeFrame ? [] : Samples.folders
        store.projectList = Samples.projects
        store.inbox = Samples.inbox
        store.settings = Samples.settings
    }

    public func refresh() async { try? await Task.sleep(for: delay) }

    public func open(_ chat: ChatStore) {
        guard chats[chat.ref] !== chat else { return }
        chats[chat.ref] = chat
        chat.opensAtTop = chatsOpenAtTop
        if let setup = setups[chat.ref] {
            setup(chat)
        } else if chat.ref == Samples.pixel {
            chat.subtitle = "Working · storefront"
            chat.isWorking = true
            chat.items = Samples.pixelChat
        } else {
            chat.subtitle = store.sessions.first { $0.chat == chat.ref }?.subtitle
            chat.items = Samples.shortChat(title: chat.ref.title)
        }
    }

    public func close(_ chat: ChatStore) {}

    public func send(_ text: String, to chat: ChatStore) async throws {
        try? await Task.sleep(for: delay)
        sent.append(text)
        chat.items.append(ChatItem(id: "sent-\(sent.count)", .user(text)))
        chat.items.append(ChatItem(id: "reply-\(sent.count)", .text("This is a sample reply. No computer is connected.")))
    }

    public func stop(_ chat: ChatStore) async throws {
        chat.isWorking = false
        chat.subtitle = "storefront"
    }

    public func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async throws {
        try? await Task.sleep(for: delay)
        store.inbox.removeAll { $0.id == "approval:\(request.id)" }
        for chat in chats.values { chat.items.removeAll { $0.content == .approval(request) } }
    }

    public func answer(_ question: QuestionRequest, in chat: ChatStore, with answer: QuestionAnswer?) async throws {
        try? await Task.sleep(for: delay)
        store.inbox.removeAll { if case .waiting(let waiting) = $0 { waiting.chat == chat.ref } else { false } }
        chat.items.removeAll { $0.content == .question(question) }
    }

    public func switchComputer() { store.toast = "Sample data has one computer" }
}
