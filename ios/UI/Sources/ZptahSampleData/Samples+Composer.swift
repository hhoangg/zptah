import Foundation
import ZptahUI

/// The states of part 3.5, one per design screen.
extension SampleBackend {
    func showComposer(_ screen: String) -> Bool {
        let pixel = Samples.pixel
        switch screen {
        case "s08", "s159":
            openChat(pixel) { chat in
                chat.subtitle = "Online · storefront"
                chat.catalog = Samples.catalog(access: "auto")
                chat.attachments = [
                    ComposerAttachment(id: "shot", name: "checkout.png", mimeType: "image/png"),
                    ComposerAttachment(id: "log", name: "error.log", mimeType: "text/plain"),
                ]
                chat.draft = "Use the new layout for the"
                chat.wantsKeyboard = true
                if screen == "s08" {
                    chat.items = [
                        Samples.speaker("9:36"),
                        ChatItem(id: "text", .text("Checkout is ready to review. Send me a screenshot if something looks off on your phone.")),
                        Samples.checkoutDocument,
                    ]
                    chat.info = "Photo scaled to 2048 px"
                } else {
                    chat.notices = [
                        ComposerNotice(kind: .tooMany, title: "Only 10 files per message", message: "2 files were left out."),
                        ComposerNotice(kind: .tooLarge, title: "video.mov is too large", message: "One message can carry about 6 MB."),
                        .photos, .microphone,
                    ]
                }
            }
        case "s26":
            openChat(pixel) { chat in
                chat.subtitle = "Online · storefront"
                chat.items = [
                    ChatItem(id: "ask", .user("Show me what changed in checkout")),
                    Samples.speaker("9:36"),
                    ChatItem(id: "text", .text("Three files changed. The total now updates as you edit the cart, and the empty cart has its own message.")),
                    ChatItem(id: "work", .live(LiveWork(title: "Worked for 3m 10s · 14 steps", steps: [
                        WorkStepRow(id: "1", kind: .read, label: "Read 6 files", note: "1.4s"),
                        WorkStepRow(id: "2", kind: .edit, label: "Edited cart-total.ts", note: "+24 −9"),
                        WorkStepRow(id: "3", kind: .run, label: "Ran npm test", note: "43 pass"),
                    ], finished: true))),
                    Samples.checkoutDocument,
                ]
                chat.dictation = DictationState(
                    text: "Make the button wider on small screens and", seconds: 7,
                    levels: [6, 12, 20, 14, 26, 18, 10, 22, 28, 16, 8, 18, 24, 30, 20, 12, 22].map { ($0 - 4) / 26 }
                )
            }
        case "s28":
            openChat(pixel) { chat in
                chat.subtitle = "Working · storefront"
                chat.isWorking = true
                chat.items = [
                    ChatItem(id: "ask", .user("Run the tests and fix what fails")),
                    Samples.speaker("9:32"),
                    ChatItem(id: "text", .text("I am on the second failure now. The refresh token expires before the session does.")),
                    ChatItem(id: "live", .live(LiveWork(title: "Working for 2m 4s", steps: [
                        WorkStepRow(id: "1", kind: .run, label: "Ran npm test", note: "41 of 43"),
                        WorkStepRow(id: "2", kind: .edit, label: "Edited session.ts", note: "+12 −4"),
                        WorkStepRow(id: "3", kind: .search, label: "Searched for refreshToken", note: "6 hits"),
                    ]))),
                ]
                chat.queued = [QueuedMessage(id: "1", text: "Also update the changelog"), QueuedMessage(id: "2", text: "Then open a pull request")]
            }
        case "s32":
            openChat(pixel) { chat in
                chat.subtitle = "Studio Mac · storefront"
                chat.items = [Samples.speaker("9:32")]
                chat.sheet = .commands
            }
        case "s33":
            openChat(pixel) { chat in
                chat.subtitle = "Studio Mac · storefront"
                chat.items = [Samples.speaker("9:32"), ChatItem(id: "text", .text("I read the whole auth module and the last three pull requests."))]
                chat.context = ContextUse(used: 351_000, window: 1_000_000, threshold: 400_000, compactWindow: "standard")
                chat.sheet = .context
            }
        case "s34":
            openChat(pixel) { chat in
                chat.subtitle = "Studio Mac · storefront"
                chat.items = [Samples.speaker("9:32")]
                chat.catalog = Samples.catalog(access: "supervised")
                chat.usage = Samples.usage
                chat.sheet = .model
            }
        case "s35":
            let resets = Calendar.current.date(bySettingHour: 15, minute: 16, second: 0, of: Self.now)!
            // Told from 1h 42m before the reset, as the design words it.
            store.clock = { resets.addingTimeInterval(-102 * 60) }
            openChat(pixel) { chat in
                chat.subtitle = "Paused · storefront"
                chat.items = [
                    ChatItem(id: "ask", .user("Run the tests and fix what fails")),
                    Samples.speaker("9:32"),
                    ChatItem(id: "text", .text("The first failure is fixed. I was half way through the second one.")),
                    ChatItem(id: "stopped", .stopped("Paused after 6m 12s")),
                ]
                var catalog = Samples.catalog(access: "supervised")
                catalog.accounts.append(.init(id: "team", provider: "claude", label: "Team"))
                chat.catalog = catalog
                chat.usage = [
                    "personal": AccountUsage(usedPercent: 91, reset: "Resets tomorrow at 9:00"),
                    "team": AccountUsage(usedPercent: 12, reset: "Resets at 6:00 PM"),
                ]
                chat.usageLimit = UsageLimit(token: "sample", resetsAt: resets)
            }
        case "s36":
            store.computer.canControl = false
            openChat(pixel) { chat in
                chat.subtitle = "Read only · storefront"
                chat.items = [
                    ChatItem(id: "ask", .user("Run the tests and fix what fails")),
                    Samples.speaker("9:32"),
                    ChatItem(id: "text", .text("Both failures are fixed and all 43 tests pass. I opened a pull request for review.")),
                    ChatItem(id: "work", .live(LiveWork(title: "Worked for 8m 40s · 31 steps", steps: [
                        WorkStepRow(id: "1", kind: .search, label: "Searched for refreshToken", note: "6 hits"),
                        WorkStepRow(id: "2", kind: .edit, label: "Edited session.ts", note: "+12 −4"),
                        WorkStepRow(id: "3", kind: .edit, label: "Edited login.spec.ts", note: "+31 −8"),
                        WorkStepRow(id: "4", kind: .run, label: "Ran npm test", note: "43 pass"),
                    ], finished: true))),
                    ChatItem(id: "pr", .changes([ChangeRow(kind: .pullRequest, note: "Fix login session timeout", title: "Pull request #128")])),
                ]
            }
        case "s158":
            openChat(pixel) { chat in
                chat.subtitle = "Studio Mac · storefront"
                chat.items = [Samples.speaker("9:32"), ChatItem(id: "text", .text("Checkout is ready to review."))]
                chat.unsent = UnsentMessage(text: "Open a pull request", problems: ["busy", "not_selected", "disabled", "too_large"].map { .of($0, computer: "Studio Mac") })
            }
        case "s187":
            openChat(ChatRef(.session, id: "sample-notes", title: "Write release notes")) { chat in
                chat.subtitle = "notes-app · Docker sandbox"
                chat.cloudInstance = "Docker sandbox"
                chat.items = [
                    ChatItem(id: "ask", .user("Write the notes for 2.4")),
                    ChatItem(id: "text", .text("The notes are ready. I grouped them into fixes and changes.")),
                ]
                chat.sheet = .wake(WakeRequest(action: .send(text: "Publish them", attachments: []), instance: "Docker sandbox", price: "About $0.36/hour"))
            }
        default:
            return false
        }
        return true
    }
}

extension SampleBackend: ComposerBackend {
    public var canRequestControl: Bool { true }
    public var canAddToFolder: Bool { true }

    public func requestControl() async throws {}

    public func send(_ message: OutgoingMessage, to chat: ChatStore) async throws {
        let files = message.attachments.map(\.name).joined(separator: ", ")
        try await send([message.text, files].filter { !$0.isEmpty }.joined(separator: "\n"), to: chat)
    }

    public func loadCatalog(_ chat: ChatStore) async throws {
        // The settings of a Mono (S49) show another access than the chats do.
        let editing = if case .monos(.edit) = store.path.last { true } else { false }
        if chat.catalog == nil { chat.catalog = Samples.catalog(access: editing ? "auto-accept-edits" : "supervised") }
    }

    public func loadUsage(_ chat: ChatStore) async throws {
        if chat.usage.isEmpty { chat.usage = Samples.usage }
    }

    public func configure(_ change: SessionChange, in chat: ChatStore) async throws {
        switch change {
        case .model(let id, _): chat.catalog?.model = id
        case .setting(let key, let value): chat.catalog?.settings[key] = value
        case .access(let mode): chat.catalog?.access = mode
        case .account(let id):
            chat.catalog?.account = id
            chat.usageLimit = nil
        case .compactWindow(let window): chat.context?.compactWindow = window
        }
    }

    public func commands(for chat: ChatStore) async throws -> [SlashItem] {
        [
            SlashItem(id: "plan", label: "Plan mode", detail: "Plan first, change files after", isMode: true, active: true),
            SlashItem(id: "draft", label: "Draft", detail: "Save the message, do not run it", isMode: true),
            SlashItem(id: "btw", label: "Side question", detail: "The answer opens on the computer"),
            SlashItem(id: "compact", label: "Compact context", detail: "Summarize older messages"),
            SlashItem(id: "folder", label: "Add to folder", detail: "Group this session"),
            SlashItem(id: "code-review", isSkill: true, label: "code-review", detail: "Review the current changes"),
        ]
    }

    public func run(_ command: String, enabled: Bool?, text: String?, in chat: ChatStore) async throws -> String? {
        command == "folder" ? "Sample data has no folders to change" : nil
    }

    public func handoff(_ chat: ChatStore) async throws -> ChatRef { ChatRef(.session, id: "sample-handoff", title: chat.ref.title) }

    public func resumeUsage(_ chat: ChatStore, atReset: Bool, enabled: Bool, wake: Bool) async throws {
        if atReset { chat.usageLimit?.resumeAtReset = enabled } else { chat.usageLimit = nil }
    }
}

extension Samples {
    static func speaker(_ time: String) -> ChatItem { ChatItem(id: "who", .speaker(name: "Pixel", look: ghost, time: time)) }

    static var checkoutDocument: ChatItem {
        ChatItem(id: "doc", .document(DocumentCard(ref: DocumentRef(chat: pixel, documentId: "checkout", title: "Checkout changes", byline: "Document by Pixel"), note: "Document · 2 min read")))
    }

    static func catalog(access: String) -> ModelCatalog {
        let efforts = [ModelCatalog.Choice(id: "low", label: "Low"), .init(id: "medium", label: "Medium"), .init(id: "high", label: "High")]
        return ModelCatalog(
            models: [
                .init(id: "sonnet", harness: "claude", name: "Sonnet 5.6", note: "Default", provider: "claude", effortKey: "effort", efforts: efforts, defaultEffort: "high", fastKey: "fast"),
                .init(id: "opus", harness: "claude", name: "Opus 5.6", note: "For hard problems", provider: "claude", effortKey: "effort", efforts: efforts, defaultEffort: "high", fastKey: "fast"),
            ],
            accounts: [.init(id: "work", provider: "claude", label: "Work"), .init(id: "personal", provider: "claude", label: "Personal")],
            accessModes: [
                .init(id: "supervised", label: "Supervised", hint: "Asks before each step"),
                .init(id: "auto-accept-edits", label: "Accept edits", hint: "Edits files without asking"),
                .init(id: "auto", label: "Auto", hint: "Asks only for risky steps"),
            ],
            harness: "claude", model: "sonnet", access: access, account: "work"
        )
    }

    static var usage: [String: AccountUsage] {
        ["work": AccountUsage(usedPercent: 42, reset: "Resets 3:16 PM"), "personal": AccountUsage(usedPercent: 91, reset: "Resets tomorrow")]
    }
}
