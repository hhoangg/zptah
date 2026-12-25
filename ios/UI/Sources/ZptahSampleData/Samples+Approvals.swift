import Foundation
import ZptahUI

/// The states of part 3.8, one per design screen.
extension SampleBackend {
    private static let dates = ChatRef(.session, id: "sample-dates", title: "Upgrade the date picker")

    /// A page on top of the tabs, over a chat that holds `items` once the page opens it.
    private func page(_ route: ApprovalsRoute, chat ref: ChatRef, subtitle: String? = nil, _ items: [ChatItem], setup: ((ChatStore) -> Void)? = nil) {
        setups[ref] = { chat in
            chat.subtitle = subtitle
            chat.items = items
            setup?(chat)
        }
        store.path = [.approvals(route)]
    }

    private func fact(_ icon: String, _ title: String, _ value: String, opens: Bool = false) -> ApprovalRequest.Fact {
        ApprovalRequest.Fact(icon: icon, title: title, value: value, opens: opens)
    }

    private func command(_ id: String, _ title: String, _ summary: String, _ detail: String, risk: ApprovalRequest.Risk?, asker: String = "Pixel") -> ApprovalRequest {
        ApprovalRequest(id: id, chat: Samples.login, asker: asker, kind: .command, risk: risk, title: title, summary: summary, detail: detail, at: Self.now)
    }

    private var edit: ApprovalRequest {
        var request = ApprovalRequest(
            id: "sample-edit-login", chat: Samples.login, asker: "Pixel", kind: .editFiles, risk: .low, title: "Edit 1 file",
            summary: "Pixel wants to change a file in storefront.", detail: "src/auth/session.ts\n+12 −4", canRemember: true, at: Self.now.addingTimeInterval(-60)
        )
        request.project = "storefront"
        return request
    }

    private var payment: BrowserApproval {
        var card = BrowserApproval(
            id: "sample-card-pay", chat: Samples.atlas, asker: "Atlas", site: "hosting.example", headline: "Pay $49.00 for the Pro plan", lines: [],
            purpose: "The free plan pauses the preview site on Friday. This looks like a payment.", categories: ["payment"],
            allowOnce: "Allow once", allowConversation: nil, deny: "Deny", answerable: false, readOnlyReason: "A phone can view or deny payments.", risk: .payment
        )
        card.amount = "$49.00"
        card.period = "every month"
        card.facts = [fact("globe", "Site", "hosting.example"), fact("card", "Item", "Pro plan"), fact("bot", "Asked by", "Atlas")]
        return card
    }

    private var vault: BrowserApproval {
        var card = BrowserApproval(
            id: "sample-card-vault", chat: Samples.atlas, asker: "Atlas", site: "login.example", headline: "Use a saved password",
            lines: ["Atlas wants to type this saved password on a different site. The password itself is never shown to the Mono or on this phone."],
            purpose: nil, categories: ["credential_entry"], allowOnce: "Allow once", allowConversation: nil, deny: "Deny",
            answerable: false, readOnlyReason: "You can deny it here", risk: .payment
        )
        card.facts = [fact("key", "Entry", "Staging admin"), fact("globe", "Saved for", "staging.example"), fact("warning", "Asked on", "login.example")]
        return card
    }

    private var form: BrowserApproval {
        var card = BrowserApproval(
            id: "sample-card-form", chat: Samples.pixel, asker: "Pixel", site: "docs.example", headline: "Submit a form on docs.example", lines: [],
            purpose: "Saving the draft lets you read it before it is published.", categories: ["send_unnamed"],
            allowOnce: "Allow once", allowConversation: "Allow in this conversation", deny: "Deny", answerable: true, readOnlyReason: nil, risk: .low
        )
        card.facts = [fact("globe", "Site", "docs.example"), fact("check", "Button", "Save draft"), fact("bot", "Asked by", "Pixel")]
        card.waitingBehind = 1
        return card
    }

    private func flows(_ id: String, deadline: TimeInterval?) -> QuestionRequest {
        QuestionRequest(id: id, questions: [
            .init(id: "flow", prompt: id == "sample-timed" ? "Which login flow should the fix cover?" : "Which login flow should it cover?", options: [
                .init(id: "email", label: "Email and password", detail: "The one that fails now"),
                .init(id: "passkey", label: "Passkey", detail: "Also covered by the tests"),
                .init(id: "both", label: "Both", detail: "Takes about 10 min longer"),
            ], allowsSeveral: false, allowsOwnAnswer: true, header: "Login flow"),
            .init(id: "checks", prompt: "Which checks should run before I open the pull request?", options: [
                .init(id: "unit", label: "Unit tests", detail: "About 2 min"),
                .init(id: "browser", label: "Browser tests", detail: "About 9 min"),
                .init(id: "types", label: "Type check", detail: "About 1 min"),
            ], allowsSeveral: true, allowsOwnAnswer: true, header: "Checks"),
        ], deadline: deadline.map { Self.now.addingTimeInterval($0) })
    }

    func showApprovals(_ screen: String) -> Bool {
        let login = Samples.login
        let pixel = Samples.pixel
        let atlas = Samples.atlas
        switch screen {
        case "s15":
            store.tab = .inbox
            store.inbox = []
            store.lookBack = [
                .init(icon: "list", title: "Action log", subtitle: "What each Mono did and who approved it"),
                .init(icon: "bell", title: "Notifications", subtitle: "Choose what reaches this phone"),
            ]
        case "s53":
            var push = command("sample-push", "Push to main", "", "git push origin main\n\n3 commits, 5 files\n  fix session timeout\n  refresh token before expiry\n  add login test", risk: .high)
            push.project = "storefront"
            push.why = "All 43 tests pass. The fix should be live before the sale starts tonight."
            push.irreversible = true
            push.facts = [fact("branch", "Branch", "main, default"), fact("code", "Changes", "+46 −13", opens: true)]
            page(.request(login, id: push.id), chat: login, [ChatItem(id: "a", .approval(push)), ChatItem(id: "b", .approval(edit))])
        case "s54":
            page(.browser(atlas, id: payment.id), chat: atlas, [ChatItem(id: "card", .browser(payment))])
        case "s55":
            page(.browser(atlas, id: vault.id), chat: atlas, [ChatItem(id: "card", .browser(vault))])
        case "s173":
            page(.browser(pixel, id: form.id), chat: pixel, [ChatItem(id: "card", .browser(form))])
        case "browserCard":
            // Not a design screen: the card in its chat, with more to read than fits one line, for the UI test.
            var upload = form
            upload.site = "a-long-name-for-one-customer.staging.files.documents.example/shared/incoming/2026"
            upload.headline = "Upload a file"
            upload.lines = ["File: customers-2026.csv", "Visible to everyone with the link"]
            page(.browser(pixel, id: upload.id), chat: pixel, [ChatItem(id: "card", .browser(upload))])
            store.path = [.chat(pixel)]
        case "s56":
            page(.question(login), chat: login, [ChatItem(id: "q", .question(flows("sample-own", deadline: nil)))]) { chat in
                chat.questionDraft = QuestionDraft(requestId: "sample-own", answer: QuestionAnswer(own: ["flow": "Email first, passkey later"]))
                chat.wantsKeyboard = true
            }
        case "s57":
            page(.question(login), chat: login, [ChatItem(id: "q", .question(flows("sample-several", deadline: 252)))]) { chat in
                chat.questionDraft = QuestionDraft(requestId: "sample-several", page: 1, answer: QuestionAnswer(choices: ["checks": ["unit", "types"]], own: ["flow": "Email first, passkey later"]))
            }
        case "s176":
            store.showsStateGallery = true
            page(.question(pixel), chat: pixel, subtitle: "Pixel · storefront", [ChatItem(id: "q", .question(flows("sample-timed", deadline: 42)))]) { chat in
                chat.questionDraft = QuestionDraft(requestId: "sample-timed", answer: QuestionAnswer(choices: ["flow": ["email"]]))
                chat.answerFailed = true
            }
        case "s58":
            store.plan = PlanRequest(
                chat: Self.dates, title: "Upgrade the date picker", intro: "Pixel wrote this plan and has not changed any file yet.",
                steps: [
                    .init(title: "Replace the calendar library", place: "package.json", files: "1 file"),
                    .init(title: "Move the 6 call sites", place: "src/checkout, src/orders", files: "6 files"),
                    .init(title: "Fix the first day of the week", place: "src/dates/locale.ts", files: "1 file"),
                    .init(title: "Add browser tests", place: "tests/dates.spec.ts", files: "1 file"),
                ],
                risks: "Orders placed during the update keep the old date format until the page reloads.", fileCount: 9, access: "Supervised"
            )
            store.path = [.approvals(.plan)]
        case "s226":
            store.remoteApprovals = false
            let request = command("sample-npm-226", "Run a command", "Pixel wants to run a command in storefront.", "npm install --save-dev vitest", risk: .medium)
            openChat(login) { chat in
                chat.subtitle = "storefront · fix/login-timeout"
                chat.items = [ChatItem(id: "u", .user("The login test fails about one run in five.")), ChatItem(id: "a", .approval(request))]
            }
        case "s227":
            store.inbox = [
                .waiting(.init(kind: .question, chat: Samples.pixel, title: "Pixel", subtitle: "Asks about the date format", at: store.clock().addingTimeInterval(-120))),
                .waiting(.init(kind: .approval, chat: Samples.atlas, title: "Atlas", subtitle: "Wants to buy the Pro plan", at: store.clock().addingTimeInterval(-720))),
            ]
            store.go(to: .approval(ChatRef(.session, id: "sample-gone", title: "Fix flaky login test"), id: "sample-gone"))
        case "s59":
            store.remoteApprovals = false
            store.computer.canControl = false
            let request = command("sample-npm-off", "Run a command", "Pixel wants to run a command in storefront.", "npm install --save-dev vitest", risk: .medium)
            page(.request(login, id: request.id), chat: login, [ChatItem(id: "a", .approval(request))])
        case "s92":
            openChat(login, opensAtTop: true) { [edit] chat in
                chat.subtitle = "storefront · fix/login-timeout"
                chat.items = [ChatItem(id: "a", .approval(edit))]
                chat.sheet = .alwaysAllow(edit)
            }
        case "s93":
            openChat(login) { chat in
                chat.subtitle = "storefront · fix/login-timeout"
                chat.isWorking = true
                chat.items = [
                    ChatItem(id: "ask", .user("The login test fails about one run in five. Find out why and fix it.")),
                    ChatItem(id: "text", .text("I found it. The session expires before the refresh runs, so I am moving the refresh earlier.")),
                    ChatItem(id: "allowed", .editsAllowed("9:41")),
                    ChatItem(id: "live", .live({
                        var work = LiveWork(title: "Working for 2m 4s", steps: [
                            WorkStepRow(id: "1", kind: .edit, label: "Edited session.ts", note: "+12 −4"),
                            WorkStepRow(id: "2", kind: .edit, label: "Edited login.spec.ts", note: "+31"),
                        ])
                        work.titleBelow = true
                        return work
                    }())),
                ]
            }
            store.succeeded = "No more edit requests in this session"
            store.toast = store.succeeded
        case "s94":
            store.path = [.approvals(.allowed(.session(login)))]
        case "s95":
            confirmOnOpen = "edit-storefront"
            store.path = [.approvals(.allowed(.session(login)))]
        case "s96":
            store.path = [.approvals(.allowed(.computer))]
        case "s97":
            revoked = ["edit-storefront", "edit-notes", "read-docs", "run-test"]
            store.path = [.approvals(.allowed(.computer))]
        case "s98":
            store.path = [.approvals(.risk)]
        case "s174":
            var long = command(
                "sample-long", "Run a long command", "",
                "$ node scripts/seed.mjs --table orders\n  --from 2023-01-01 --to 2023-12-31\n  --columns id,total,status,created\n  --rewrite status=paid:complete\n  --rewrite status=void:cancelled\n  …", risk: .medium
            )
            long.truncated = true
            long.totalCharacters = 21_400
            page(.request(login, id: long.id), chat: login, [ChatItem(id: "a", .approval(long))])
        case "s175":
            store.path = [.approvals(.answerStates)]
        default:
            return false
        }
        return true
    }
}

extension SampleBackend: ApprovalsBackend {
    public func answer(_ card: BrowserApproval, with answer: ApprovalPolicy.BrowserAnswer) async throws {
        for chat in openChats { chat.items.removeAll { if case .browser(let shown) = $0.content { shown.id == card.id } else { false } } }
    }

    public func keepOpen(_ question: QuestionRequest, in chat: ChatStore) async throws {
        var kept = question
        kept.deadline = nil
        chat.items = chat.items.map { $0.content == .question(question) ? ChatItem(id: $0.id, .question(kept)) : $0 }
    }
}

extension SampleBackend: AllowListBackend {
    public func revoke(_ ids: [String], in scope: AllowedScope) {
        revoked.formUnion(ids)
        confirmOnOpen = nil
    }

    public func allowedActions(_ scope: AllowedScope) -> AllowedList {
        let storefront = AllowedList.Entry(id: "edit-storefront", kind: .edit, title: "Edit files in storefront", note: "This phone · 9:41")
        let docs = AllowedList.Entry(id: "read-docs", kind: .site, title: "Read docs.example", note: "Studio Mac · 9:20", subject: "docs.example")
        func left(_ entries: [AllowedList.Entry]) -> [AllowedList.Entry] { entries.filter { !revoked.contains($0.id) } }
        let groups: [AllowedList.Group]
        switch scope {
        case .session:
            groups = [
                .init(title: "Until this session ends", entries: left([storefront])),
                .init(title: "Saved for the project", entries: left([docs]), note: "Websites and commands allowed on the computer are saved with it. Later sessions of storefront use them too."),
                .init(title: "Always asks", entries: [
                    .init(id: "always-pay", kind: .payment, title: "Payments", note: "Only on the computer"),
                    .init(id: "always-password", kind: .password, title: "Saved passwords on another site", note: "Only on the computer"),
                ]),
            ]
        case .computer:
            groups = [
                .init(title: "Fix flaky login test · until it ends", chat: Samples.login, entries: left([storefront])),
                .init(title: "Write release notes · until it ends", chat: ChatRef(.session, id: "sample-notes", title: "Write release notes"), entries: left([.init(id: "edit-notes", kind: .edit, title: "Edit files in notes-app", note: "Studio Mac · 8:55")])),
                .init(title: "Saved for storefront, every session", entries: left([docs, .init(id: "run-test", kind: .command, title: "Run npm test", note: "Studio Mac · yesterday", subject: "npm test")])),
            ]
        }
        let shown = groups.filter { !$0.entries.isEmpty }
        let intro = scope == .computer
            ? "File edits end with their session. Websites and commands stay saved for the project until you revoke them."
            : "These steps run without asking."
        return AllowedList(intro: intro, groups: shown.allSatisfy { $0.title == "Always asks" } ? [] : shown)
    }
}
