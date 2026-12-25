import ActivityKit
import SwiftUI
import UserNotifications
import ZptahShared
import ZptahUI

/// Real iOS notifications and Live Activities with invented content, to look at the content extension, the widget
/// extension and the action rules in the simulator. `-screen s223` … `s281`; nothing here is part of the released app.
@MainActor
final class SampleNotifications: NSObject, ObservableObject, UNUserNotificationCenterDelegate {
    static let shared = SampleNotifications()
    static let screens = ["s223", "s224", "s232", "s233", "s235", "s236", "s237", "s238", "s239", "s240", "s241", "s242", "s243", "s244", "s245", "s246", "s247", "s248", "s249", "s250", "s273", "s274", "s275", "s276", "s278", "s279", "s280", "s281", "s273hidden", "signedOut"]

    /// Stands in for the computer: it has whatever the notification shows.
    private final class Computer: ActionComputer {
        let payload: NotificationPayload
        init(_ payload: NotificationPayload) { self.payload = payload }
        var canControl: Bool { true }
        var remoteApprovals: Bool { true }
        func mayAllow(_ approval: [String: Any]) -> Bool { true }
        func close() {}
        func request(_ method: String, _ params: [String: Any], command: String) async throws -> [String: Any] {
            guard method == "conversation.read" else { return [:] }
            var result: [String: Any] = [:]
            if let id = payload.requestId, let label = payload.label, let detail = payload.detail {
                result["approvals"] = [["requestId": id, "label": label, "detail": detail, "risk": "low"]]
            }
            if let id = payload.requestId.flatMap({ Int($0) }), let asked = payload.question {
                result["question"] = ["requestId": id, "questions": [["id": asked.id, "prompt": asked.prompt, "allowCustom": asked.allowCustom,
                                                                     "options": asked.options.map { ["id": $0.id, "label": $0.label] }] as [String: Any]]]
            }
            return result
        }
    }

    private var current: NotificationPayload?
    /// What the last button came to, shown by the app: a UI test cannot rely on reading it off the lock screen.
    @Published private(set) var outcome: String?
    private lazy var runner = NotificationActionRunner { [unowned self] _ in
        guard let current else { throw ActionFailure.offline }
        return Computer(current)
    }

    func start(_ screen: String) async {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.setNotificationCategories(NotificationRules.categories)
        _ = try? await center.requestAuthorization(options: [.alert, .sound])
        center.removeAllDeliveredNotifications()
        center.removeAllPendingNotificationRequests()
        let state = SharedState()
        state.signedIn = screen != "signedOut"
        // The design shows names on the card (S273 to S276), so the setting is off except for the covered variant.
        state.hideWhileLocked = screen == "s273hidden"
        for desktop in ["studio", "build"] { state.setControl(true, desktop) }
        for activity in Activity<TurnActivityAttributes>.activities { await activity.end(nil, dismissalPolicy: .immediate) }
        if let (turn, activity) = SampleNotes.activity(screen) {
            _ = try? Activity.request(attributes: TurnActivityAttributes(turn), content: .init(state: activity, staleDate: nil), pushType: nil)
            return
        }
        // Late enough for a test to lock the phone or go home first.
        let delay = Double(UserDefaults.standard.integer(forKey: "after"))
        for (index, note) in SampleNotes.posted(screen).enumerated() {
            let content = UNMutableNotificationContent()
            let words = note.words ?? NotificationText.alert(note.payload)
            content.title = words.title
            content.body = words.body
            content.categoryIdentifier = note.category ?? NotificationRules.category(note.payload, canControl: true).rawValue
            content.threadIdentifier = note.thread ?? "studio.\(index)"
            content.userInfo = note.payload.userInfo
            // The last of the list arrives first, so that the first one is on top.
            let count = SampleNotes.posted(screen).count
            let after = max(1, delay) + Double(count - index - 1) * 0.3
            try? await center.add(UNNotificationRequest(identifier: "sample-\(index)", content: content, trigger: UNTimeIntervalNotificationTrigger(timeInterval: after, repeats: false)))
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .list]
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let action = response.actionIdentifier
        let typed = (response as? UNTextInputNotificationResponse)?.userText
        let info = response.notification.request.content.userInfo
        let identifier = response.notification.request.identifier
        guard let payload = NotificationPayload.parse(info) else { return }
        await answer(action, payload, typed: typed, identifier: identifier)
    }

    private func answer(_ action: String, _ payload: NotificationPayload, typed: String?, identifier: String) async {
        current = payload
        guard let result = await runner.run(action, payload, typed: typed, signedIn: { true }) else { return }
        var replaced = payload
        replaced.result = result
        let words = NotificationText.alert(replaced)
        outcome = words.title
        let content = UNMutableNotificationContent()
        content.title = words.title
        content.body = words.body
        content.categoryIdentifier = NotificationRules.category(replaced, canControl: true).rawValue
        content.userInfo = replaced.userInfo
        try? await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: identifier, content: content, trigger: nil))
    }
}

/// The invented content.
enum SampleNotes {
    struct Note {
        var payload: NotificationPayload
        var words: (title: String, body: String)?
        var category: String?
        var thread: String?
    }

    private static func ago(_ minutes: Double) -> Double { (Date().timeIntervalSince1970 - minutes * 60) * 1000 }

    private static func payload(_ kind: NotificationPayload.Kind, _ title: String, mono: Bool = false, desktop: String = "studio", minutes: Double = 0) -> NotificationPayload {
        var payload = NotificationPayload(kind: kind, desktopId: desktop, desktopName: desktop == "studio" ? "Studio Mac" : "build-box",
                                          chat: ChatRef(mono ? .mono : .session, id: "sample-" + String(title.lowercased().filter { $0.isLetter }), title: title))
        payload.at = ago(minutes)
        payload.project = "storefront"
        payload.asker = "Pixel"
        return payload
    }

    static func low(minutes: Double = 0) -> NotificationPayload {
        var p = payload(.approval, "Fix flaky login test", minutes: minutes)
        p.requestId = "sample-edit"
        p.risk = .low
        p.label = "Edit 1 file"
        p.summary = "Pixel wants to change a file in storefront."
        p.detail = "src/auth/session.ts\n+12 −4"
        return p
    }

    static func high(minutes: Double = 0) -> NotificationPayload {
        var p = payload(.approval, "Fix flaky login test", minutes: minutes)
        p.requestId = "sample-push"
        p.risk = .high
        p.label = "Push to main"
        p.summary = "Pixel wants to publish 3 commits to the default branch."
        p.detail = "git push origin main"
        return p
    }

    static func pay(minutes: Double = 0) -> NotificationPayload {
        var p = payload(.browser, "Atlas", mono: true, minutes: minutes)
        p.requestId = "sample-card"
        p.risk = .payment
        p.money = true
        p.asker = "Atlas"
        p.label = "Pay $49.00"
        p.summary = "Atlas reached a checkout page. This looks like a payment."
        p.detail = "hosting.example\nPro plan, monthly"
        return p
    }

    static func question(minutes: Double = 4) -> NotificationPayload {
        var p = payload(.question, "Fix flaky login test", minutes: minutes)
        p.requestId = "7"
        p.question = .init(id: "flow", prompt: "Which login flow should it cover?",
                           options: [.init(id: "email", label: "Email and password"), .init(id: "passkey", label: "Passkey"), .init(id: "both", label: "Both")], allowCustom: true)
        return p
    }

    static func finished(minutes: Double = 9, title: String = "Write release notes", text: String = "The notes are ready. I grouped them into 4 fixes and 2 changes, and I left out the internal ones.") -> NotificationPayload {
        var p = payload(.finished, title, minutes: minutes)
        p.project = "notes-app"
        p.text = text
        return p
    }

    static func failed(minutes: Double = 120) -> NotificationPayload {
        var p = payload(.failed, "Import old orders", minutes: minutes)
        p.project = "infra"
        p.text = "A migration could not start: the table already exists."
        return p
    }

    private static func hidden(_ p: NotificationPayload, _ project: String, desktop: String? = nil) -> NotificationPayload {
        var p = p
        p.content = false
        p.project = project
        return p
    }

    private static func result(_ p: NotificationPayload, _ state: NotificationOutcome, retry: String? = nil, text: String? = nil) -> NotificationPayload {
        var p = p
        p.result = .init(state: state, retry: retry, text: text)
        return p
    }

    static func posted(_ screen: String) -> [Note] {
        let note = { (p: NotificationPayload) in Note(payload: p) }
        let kinds = [low(), high(minutes: 1), pay(minutes: 3), question(), finished(), failed()].map(note)
        switch screen {
        case "s223":
            var npm = high()
            npm.risk = nil
            npm.summary = "run npm install in storefront"
            var asks = question(minutes: 2)
            asks.chat = ChatRef(.mono, id: "sample-pixel", title: "Pixel")
            asks.question?.prompt = "Which date format should the release notes use?"
            var relay = payload(.message, "Relay", mono: true, minutes: 18)
            relay.asker = "Relay"
            relay.text = "The build is green on main. Pixel can publish now."
            var chief = payload(.delivery, "Release", minutes: 24)
            chief.asker = "Chief"
            return [note(npm), note(asks), note(finished()), note(relay), note(chief)]
        case "s224":
            var relay = payload(.message, "Relay", mono: true, minutes: 18)
            relay.asker = "Relay"
            relay.content = false
            relay.project = nil
            var unreadable = Note(payload: payload(.test, "zptah", minutes: 60))
            unreadable.words = NotificationText.unreadable
            return [note(hidden(high(), "storefront")), note(hidden(finished(), "notes-app")), note(relay), note(payload(.test, "zptah", minutes: 20)), unreadable]
        case "s232": return kinds
        case "s233": return [note(low())]
        case "s235", "s246": return [note(low())]
        case "s236": return [note(high())]
        case "s237": return [note(pay())]
        case "s238", "s239": return [note(question())]
        case "s240", "s241": return [note(finished())]
        case "s242": return [note(failed())]
        case "s243", "s244":
            let stacked: [NotificationPayload] = [high(minutes: 1), pay(minutes: 3), question(), low(minutes: 6)]
            var needs = stacked.map { Note(payload: $0, thread: "studio.needs") }
            if screen == "s243" {
                var nightly = finished(minutes: 18, title: "Nightly import", text: "212 orders were imported.")
                nightly.desktopId = "build"
                var other = finished(minutes: 30, title: "Nightly report", text: "The report is ready.")
                other.desktopId = "build"
                needs += [Note(payload: nightly, thread: "build.done"), Note(payload: other, thread: "build.done")]
            }
            return needs
        case "s245": return [note(low()), note(finished()), note(high(minutes: 18))]
        case "s247":
            return [result(low(), .allowed), result(high(), .denied), result(pay(), .paymentDenied),
                    result(question(), .answered, text: "Email first, passkey later"), result(finished(), .replied)].map(note)
        case "s248": return [note(result(low(), .notSent, retry: "ALLOW"))]
        case "s249": return [note(result(low(minutes: 1), .alreadyAnswered))]
        case "s250":
            return [NotificationOutcome.needsComputer, .readOnly, .remoteOff, .tooLate, .signedOut].map { note(result(low(), $0)) }
        case "signedOut": return [note(low())]
        default: return []
        }
    }

    static func turn(_ screen: String) -> (TurnActivity, TurnActivity.State)? {
        let now = Date().timeIntervalSince1970
        let login = TurnActivity(desktopId: "studio", desktopName: "Studio Mac", target: "session", chatId: "sample-login", title: "Fix flaky login test", project: "storefront")
        let orders = TurnActivity(desktopId: "studio", desktopName: "Studio Mac", target: "session", chatId: "sample-orders", title: "Import old orders", project: "infra")
        return switch screen {
        case "running": (login, .init(phase: .running, line: "Running npm test", startedAt: now - 724))
        case "waiting": (login, .init(phase: .waiting, line: "Which login flow should it cover?", startedAt: now - 60, endedAt: now))
        case "finished": (login, .init(phase: .finished, line: "Finished. All 43 tests pass.", startedAt: now - 840, endedAt: now))
        case "failed": (orders, .init(phase: .failed, line: "Failed. The model did not answer.", startedAt: now - 360, endedAt: now))
        default: nil
        }
    }

    static func activity(_ screen: String) -> (TurnActivity, TurnActivity.State)? {
        switch screen {
        case "s273", "s273hidden", "s278": turn("running")
        case "s274", "s279":
            turn("waiting").map { turn, state in
                var state = state
                if screen == "s274" { state.line = "Which login flow to cover?" }
                return (turn, state)
            }
        case "s275", "s280": turn("finished")
        case "s276", "s281": turn("failed")
        default: nil
        }
    }

    /// S225, S234 and S277.
    @MainActor static func page(_ screen: String) -> AnyView? {
        switch screen {
        case "s225": return AnyView(TapDestinationsPage())
        case "s234":
            var done = finished()
            done.text = "The notes are ready, 4 fixes and 2 changes."
            var broke = failed()
            broke.text = "A migration could not start."
            // The design's short words.
            var edit = low(), push = high(), buy = pay()
            edit.summary = "edit session.ts in storefront"
            push.summary = "push 3 commits to main"
            buy.summary = "$49.00 to hosting.example"
            return AnyView(BannerKindsPage([
                ("Low-risk approval", edit), ("High-risk approval", push), ("Payment", buy), ("Session question", question()),
                ("Finished session", done), ("Failed session", broke),
            ]))
        case "s277":
            let rows = [("Running", "Time since the turn started", "running"), ("Waiting", "A question or an approval waits", "waiting"),
                        ("Finished", "Stays 4 minutes, then goes away", "finished"), ("Failed", "Stays until it is opened", "failed")]
            return AnyView(IslandPage(rows.compactMap { title, note, phase in
                turn(phase).map { (title, note, TurnActivityParts(turn: $0.0, state: $0.1, hide: false)) }
            }))
        default: return nil
        }
    }
}
