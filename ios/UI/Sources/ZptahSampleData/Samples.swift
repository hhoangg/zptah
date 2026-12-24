import Foundation
import ZptahUI

/// The invented workspace of the design file (screens S01, S02, S03, S04 and S06).
@MainActor
enum Samples {
    static let pixel = ChatRef(.mono, id: "sample-pixel", title: "Pixel")
    static let atlas = ChatRef(.mono, id: "sample-atlas", title: "Atlas")
    static let ghost = MonoLook(.ghost, MonoLook.yellow)

    static func ago(minutes: Double) -> Date { SampleBackend.now.addingTimeInterval(-minutes * 60) }

    static let monos = [
        MonoSummary(id: pixel.id, name: "Pixel", look: ghost, line: "Wants to run npm install", activity: .needsYou, at: ago(minutes: 1)),
        MonoSummary(id: "sample-relay", name: "Relay", look: MonoLook(.robot, MonoLook.blue), line: "Watching the build on main", activity: .working, at: ago(minutes: 0)),
        MonoSummary(id: atlas.id, name: "Atlas", look: MonoLook(.cat, MonoLook.green), line: "Your research notes are ready", activity: .unread(2), at: ago(minutes: 24)),
    ]

    static func session(_ id: String, _ title: String, _ project: String, _ place: String, _ status: SessionSummary.Status, _ minutes: Double) -> SessionSummary {
        var session = SessionSummary(id: "sample-\(id)", title: title, project: project, place: place, status: status, at: ago(minutes: minutes))
        session.projectId = "p-\(project)"
        session.agent = "claude"
        if place == "cloud" { session.cloudKind = "sandbox" }
        return session
    }

    static let sessions = [
        session("login", "Fix flaky login test", "storefront", "fix/login-timeout", .working, 2),
        session("dates", "Upgrade the date picker", "storefront", "chore/dates", .needsYou, 4),
        session("cart", "Rework the empty cart", "storefront", "feat/empty-cart", .working, 9),
        session("notes", "Write release notes", "notes-app", "cloud", .done, 18),
        session("copy", "Checkout copy", "storefront", "main", .done, 60),
        session("orders", "Import old orders", "infra", "main", .failed, 120),
        session("reviews", "Reply to the reviews", "notes-app", "docs/reviews", .done, 180),
        session("branches", "Clean up old branches", "infra", "main", .done, 300),
        session("roadmap", "Draft the roadmap", "notes-app", "main", .done, 360),
    ]

    /// Home as S01 draws it. The design's Home and Sessions disagree about the same sessions (S01 has the date picker
    /// idle for an hour, S02 has it waiting for 4 minutes), so one list cannot be both.
    static let homeSessions = [
        session("login", "Fix flaky login test", "storefront", "fix/login-timeout", .working, 2),
        session("notes", "Write release notes", "notes-app", "main", .done, 18),
        session("dates", "Upgrade the date picker", "storefront", "chore/dates", .idle, 60),
        session("orders", "Import old orders", "infra", "main", .done, 120),
        session("copy", "Checkout copy", "storefront", "main", .done, 180),
    ]

    static let folders = [SessionFolder(id: "sample-checkout", name: "Checkout redesign", sessionIds: ["sample-login", "sample-cart", "sample-copy"], projectId: "p-storefront")]

    static let projects = [
        ProjectSummary(id: "p-storefront", name: "storefront", branch: "main"), ProjectSummary(id: "p-notes-app", name: "notes-app", branch: "main"),
        ProjectSummary(id: "p-infra", name: "infra", branch: "main"),
    ]

    static let inbox: [InboxItem] = [
        .approval(ApprovalRequest(
            id: "sample-edit", chat: pixel, asker: "Pixel", kind: .editFiles, risk: .low, title: "Edit 1 file",
            summary: "Pixel wants to change a file in storefront.", detail: "src/auth/session.ts\n+12 −4", canRemember: true, at: ago(minutes: 1)
        )),
        .approval(ApprovalRequest(
            id: "sample-pay", chat: atlas, asker: "Atlas", kind: .payment, risk: .high, title: "Pay $49.00",
            summary: "Atlas reached a checkout page. This looks like a payment.", detail: "hosting.example\nPro plan, monthly\nAmount on the page: $49.00", at: ago(minutes: 3)
        )),
        .waiting(.init(kind: .question, chat: ChatRef(.session, id: "sample-login", title: "Fix flaky login test"), title: "Which login flow to cover?", subtitle: "Fix flaky login test · Question")),
    ]

    static let settings = SettingsSummary(computers: 3, notificationsOn: true, usagePercent: 42, vaultEntries: 6, cloudRunning: 1, devicesToConfirm: 1, invitesLeft: 2, staysConnected: true)

    static let pixelChat: [ChatItem] = [
        ChatItem(id: "day", .day("Today")),
        ChatItem(id: "ask", .user("Run the tests and fix what fails")),
        ChatItem(id: "who", .speaker(name: "Pixel", look: ghost, time: "9:32")),
        ChatItem(id: "found", .text("Two of 43 tests fail, both in the login flow. The session timeout is shorter than the token refresh.")),
        ChatItem(id: "work", .work("Worked for 2m 4s · 12 steps", running: false)),
        ChatItem(id: "approve", .approval(ApprovalRequest(
            id: "sample-npm", chat: pixel, asker: "Pixel", kind: .command, risk: .medium, title: "Run a command",
            summary: "Pixel wants to run a command in storefront.", detail: "npm install --save-dev vitest", at: SampleBackend.now
        ))),
        ChatItem(id: "meanwhile", .text("While you decide, I am updating the token refresh.")),
        ChatItem(id: "files", .files([
            FileNote(name: "session.ts", note: "Refresh moved 60 s earlier"),
            FileNote(name: "login.spec.ts", note: "New test for a late sign-in"),
            FileNote(name: "README.md", note: "One line about the timeout"),
            FileNote(name: "CHANGELOG.md", note: "A line for release 2.4"),
        ])),
    ]

    static func shortChat(title: String) -> [ChatItem] {
        var items = [
            ChatItem(id: "day", .day("Today")),
            ChatItem(id: "ask", .user(title)),
            ChatItem(id: "text", .text("This is a **sample** conversation. No computer is connected.")),
        ]
        if title == "Fix flaky login test" {
            items.append(ChatItem(id: "question", .question(QuestionRequest(id: "sample-question", questions: [
                .init(id: "flow", prompt: "Which login flow should the fix cover?", options: [
                    .init(id: "email", label: "Email and password", detail: "The one that fails now"),
                    .init(id: "passkey", label: "Passkey", detail: "Also covered by the tests"),
                    .init(id: "both", label: "Both", detail: "Takes about 10 min longer"),
                ], allowsSeveral: false, allowsOwnAnswer: true),
            ]))))
        }
        return items
    }
}
