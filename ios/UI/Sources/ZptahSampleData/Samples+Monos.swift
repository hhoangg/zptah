import Foundation
import ZptahUI

/// The states of part 3.6, and what the sample computer does with a Mono.
extension SampleBackend {
    func showMonos(_ screen: String) -> Bool {
        let pixel = Samples.pixel.id
        func page(_ route: MonosRoute) { store.path = [.monos(route)] }
        /// The details of Pixel, under one of the sheets or scrolled down.
        func details(_ anchor: String? = nil) {
            store.showsStateGallery = anchor != nil
            store.monoAnchor = anchor
            page(.details(mono: pixel))
        }
        func list(_ monos: [MonoSummary]) {
            store.monos = monos
            page(.list)
        }
        switch screen {
        case "s39":
            store.monos = Samples.allMonos
            let scout = store.monos.first { $0.id == "sample-scout" }!.chat
            openChat(scout) { chat in
                chat.subtitle = "Online · no project yet"
                chat.isNew = true
            }
        case "s40":
            store.chief = Samples.chiefRow
            list(Samples.allMonos + Samples.hiddenMonos)
            for mono in Samples.hiddenMonos { store.setHidden(true, mono: mono.id) }
        case "s41":
            store.projectList = Array(store.projectList.prefix(2))
            store.monoDraftName = "Scout"
            page(.create)
        case "s42": details()
        case "s43": details("habits")
        case "s44": page(.file(mono: pixel, file: .memory))
        case "s45": page(.habit(mono: pixel, habit: "sample-report"))
        case "s46": page(.tasks(mono: pixel))
        case "s47":
            store.monoBoards[pixel] = Samples.boardWithAbout
            page(.tasks(mono: pixel))
            store.monoSheet = .task(mono: pixel, id: "sample-publish")
        case "s48": page(.log(mono: pixel))
        case "s49": page(.edit(mono: pixel))
        case "s50": page(.browser(mono: pixel))
        case "s51":
            page(.edit(mono: pixel))
            store.monoSheet = .fullAccess(Samples.pixelDetails)
        case "s52":
            details("mind")
            store.monoSheet = .reset(Samples.pixelDetails)
        case "s165":
            var first = Samples.pixelDetails
            first.line = "The notes are ready"
            first.activity = .unread(1)
            first.at = Samples.ago(minutes: 18)
            var relay = Samples.monos[1]
            relay.line = "The build is green on main"
            relay.activity = .idle
            relay.at = Samples.ago(minutes: 60)
            list([first, relay])
            var sheet = first
            sheet.line = "Release notes and QA"
            store.monoSheet = .actions(sheet)
        case "s166":
            store.monos = Samples.hiddenMonos
            for mono in Samples.hiddenMonos { store.setHidden(true, mono: mono.id) }
            page(.hidden)
        case "s167":
            store.showsStateGallery = true
            store.monos = Samples.allMonos
            page(.createBrowser(mono: "sample-scout"))
        case "s168":
            page(.problems(mono: pixel))
        default:
            return false
        }
        return true
    }
}

extension Samples {
    static let pixelDetails = MonoSummary(id: pixel.id, name: "Pixel", look: ghost, line: "Release notes and QA for storefront", activity: .working, at: ago(minutes: 1))

    static let chiefRow = MonoSummary(id: "chief", name: "Chief", look: MonoLook(.rocket, MonoLook.orange), line: "1 command waits for you", activity: .needsYou, at: ago(minutes: 2))

    static let allMonos = monos + [
        MonoSummary(id: "sample-scout", name: "Scout", look: MonoLook(.dino, MonoLook.violet), line: "No messages yet", activity: .idle, at: ago(minutes: 60 * 24)),
        MonoSummary(id: "sample-ember", name: "Ember", look: MonoLook(.mushroom, MonoLook.pink), line: "Paused the nightly check", activity: .idle, at: ago(minutes: 60 * 72)),
    ]

    static let hiddenMonos = [
        MonoSummary(id: "sample-ledger", name: "Ledger", look: MonoLook(.frog, MonoLook.teal), line: "Paused the nightly check", activity: .idle, at: ago(minutes: 60 * 24)),
        MonoSummary(id: "sample-quarterly", name: "Quarterly planning assistant", look: MonoLook(.rocket, MonoLook.orange), line: "Plan for the next quarter", activity: .idle, at: ago(minutes: 60 * 72)),
    ]

    static var monoDetails: MonoDetails {
        var details = MonoDetails()
        details.about = "Release notes and QA for storefront"
        details.working = true
        details.model = "Sonnet 5.6"
        details.stats = [.init("3", "PRs merged"), .init("+412", "Lines changed"), .init("7", "Sessions today")]
        details.openTasks = 6
        details.tasksNeedingYou = 2
        details.sessionsNote = "1 working, 3 done"
        details.actions = [
            .init(id: "sample-notes", name: "Draft the release notes", note: "Reads merged pull requests"),
            .init(id: "sample-staging", name: "Check the staging site", note: "Opens 5 pages and reports"),
        ]
        // Half a year of invented days, the same at every run.
        details.contributions = (0..<182).map { day in
            let roll = (day * 37 + day / 7 * 11) % 23
            return roll > 20 ? 4 : roll > 15 ? 1 : 0
        }
        details.streak = 14
        var report = MonoDetails.Habit(
            id: "sample-report", name: "Morning test report", subtitle: "Every weekday at 9:00", schedule: "Weekdays, 9:00", value: "Next 9:00",
            instructions: "Run the whole test suite on main. If something fails, find the change that broke it and tell me in one short paragraph. Say nothing when all tests pass."
        )
        report.nextRun = "Tomorrow, 9:00"
        report.lastRun = "Today, took 4m"
        report.runs = [
            .init(id: "1", title: "Today, 9:00", note: "All 43 tests pass", failed: false, duration: "4m 02s"),
            .init(id: "2", title: "Yesterday, 9:00", note: "2 failures, cause found", failed: true, duration: "6m 48s"),
            .init(id: "3", title: "Monday, 9:00", note: "All 43 tests pass", failed: false, duration: "3m 57s"),
            .init(id: "4", title: "Friday, 9:00", note: "All 42 tests pass", failed: false, duration: "4m 10s"),
        ]
        var clean = MonoDetails.Habit(id: "sample-clean", name: "Weekly clean-up", subtitle: "Fridays at 17:00", schedule: "Fridays, 17:00", value: "Paused")
        clean.paused = true
        details.habits = [report, .init(id: "sample-watch", name: "Watch the release branch", subtitle: "Every 30 minutes", schedule: "Every 30 minutes"), clean]
        details.documents = [
            .init(id: "sample-release", title: "Release notes 2.4", note: "Today · 3 min read", isVisual: false),
            .init(id: "sample-coverage", title: "Test coverage", note: "Yesterday · visual card", isVisual: true),
            .init(id: "sample-plan", title: "QA plan", note: "Monday · 2 min read", isVisual: false),
        ]
        details.factCount = 24
        details.playbookNote = "Nightly check on"
        details.heartbeatMinutes = 0
        details.acceptsPeerMessages = true
        details.hardRules = [.init(id: "payments-ask", title: "Payments always ask", note: "At every browser and access level")]
        details.projectIds = ["p-storefront", "p-notes-app"]
        details.browserLabel = "Act for me"
        details.resetFilesLabel = "Claude Code"
        return details
    }

    static let memory = """
    # Memory
    - 2026-12-12 · ✔ Release notes go out only after the build on main is green. · type decision
    - 2026-12-03 · ✔ storefront uses two-space indentation and named exports. · type convention
    - 2026-12-20 · ? The staging site is slow before 8:00 because of the nightly import. · type gotcha
    - 2026-11-28 · ⚠ Browser tests need the seed data loaded first. · type gotcha
    """

    static let board = MonoBoard(tasks: [
        MonoTask(id: "sample-publish", title: "Publish the 2.4 release notes", lane: .needsYou, priority: .high, line: "Waiting for you · high priority",
                 notes: [.init(byline: "Mono · 9:40", body: "All 43 tests pass on main.")]),
        MonoTask(id: "sample-cart", title: "Drop the old cart API?", lane: .needsYou, line: "Waiting for you · asked 9:12"),
        MonoTask(id: "sample-login", title: "Fix the flaky login test", lane: .doing, line: "Session working for 12m"),
        MonoTask(id: "sample-pr", title: "Pull request #128", lane: .waiting, line: "Waits on review · check Friday"),
        MonoTask(id: "sample-seed", title: "Update the test seed data", lane: .todo, line: "Normal priority"),
        MonoTask(id: "sample-icons", title: "Remove unused icons", lane: .todo, priority: .low, line: "Low priority"),
    ], open: 6, closed: 9)

    static var boardWithAbout: MonoBoard {
        var board = board
        board.tasks[0].about = "The notes are ready. I need your go before they are public."
        return board
    }

    static let log = MonoLogPage(entries: [
        .init(id: 5, day: "Today", what: "Pushed 2 commits", why: "the login fix passed all tests", meta: "No approval needed · 9:41", outcome: "Done", tone: .done),
        .init(id: 4, day: "Today", what: "Pay for the Pro plan", why: "the trial ends on Friday", meta: "You, on a paired device · 9:20", outcome: "Declined", tone: .plain),
        .init(id: 3, day: "Today", what: "Started a session", why: "the login test failed again", meta: "No approval needed · 9:02", outcome: "Done", tone: .done),
        .init(id: 2, day: "Yesterday", what: "Edited its memory", why: "you confirmed the release rule", meta: "No approval needed · 18:15", outcome: "Done", tone: .done),
        .init(id: 1, day: "Yesterday", what: "Sent a form", why: "the page asked for extra data", meta: "You, on the computer · 16:50", outcome: "Refused", tone: .bad),
    ], more: false, classes: [.init(id: "commit", label: "Commits"), .init(id: "session", label: "Sessions")], outcomes: [.init(id: "done", label: "Done"), .init(id: "refused", label: "Refused")])

    static let browser = MonoBrowser(
        enabled: true, profileId: "pixel", profileName: "Pixel only", trust: .act,
        blocked: ["https://ads.example", "https://social.example", "https://shop.example"], allowed: [],
        profiles: [.init(id: "pixel", name: "Pixel only")],
        activity: [.init(icon: "file", text: "Read docs.example", time: "9:38"), .init(icon: "edit", text: "Filled a search form", time: "9:31")]
    )

    static let newProfiles = [
        MonoBrowser.Profile(id: "scout", name: "Scout", note: "Empty profile for this Mono"),
        MonoBrowser.Profile(id: "shop", name: "Shop testing", note: "Used by Pixel"),
    ]
}

extension SampleBackend: MonosBackend {
    public var canUsePasskey: Bool { true }
    public var offersReset: Bool { true }

    public func sessions(of mono: String) -> [SessionSummary] { Array(Samples.sessions.prefix(4)) }

    public func details(of mono: String) async throws -> MonoDetails {
        var details = Samples.monoDetails
        // S52 shows the Mono idle.
        if store.monoAnchor == "mind" { details.working = false }
        return details
    }

    public func file(_ file: MonoFile, of mono: String) async throws -> String {
        switch file {
        case .memory: Samples.memory
        case .soul: "## Who I am\n\nA careful release helper for storefront. I say what I checked and what I did not."
        case .playbook: "## Nightly check\n\nRun the tests on main at 2:00 and write down what failed."
        }
    }

    public func run(action: String, of mono: String) async throws {}

    public func board(of mono: String) async throws -> MonoBoard { store.monoBoards[mono] ?? Samples.board }

    public func change(_ change: MonoTaskChange, task: String, of mono: String) async throws -> MonoBoard {
        if sampleUnreachable { throw BackendError("The server could not be reached.") }
        var board = try await board(of: mono)
        guard let at = board.tasks.firstIndex(where: { $0.id == task }) else { return board }
        switch change {
        case .done: board.tasks[at].lane = .closed; board.open -= 1; board.closed += 1
        case .reopen: board.tasks[at].lane = .todo; board.open += 1; board.closed -= 1
        case .delete: if board.tasks.remove(at: at).lane != .closed { board.open -= 1 }
        case .priority(let priority): board.tasks[at].priority = priority
        case .note(let body): board.tasks[at].notes.append(.init(byline: "You · now", body: body))
        }
        return board
    }

    public func log(of mono: String, kind: String?, outcome: String?, before: Int?) async throws -> MonoLogPage { Samples.log }

    public func createMono(name: String, look: MonoLook, projects: [String]) async throws -> ChatRef {
        let id = "sample-new-\(store.monos.count)"
        let mono = MonoSummary(id: id, name: name, look: look, line: "No messages yet", activity: .idle, at: Self.now)
        store.monos.append(mono)
        return mono.chat
    }

    public func update(_ change: MonoChange, mono: String) async throws {
        guard let at = store.monos.firstIndex(where: { $0.id == mono }) else { return }
        if case .name(let name) = change { store.monos[at].name = name }
        if case .look(let look) = change { store.monos[at].look = look }
    }

    public func browser(of mono: String) async throws -> MonoBrowser {
        var browser = Samples.browser
        if mono != Samples.pixel.id {
            browser = MonoBrowser(enabled: false, profiles: Samples.newProfiles)
        }
        return browser
    }

    public func change(_ change: MonoBrowserChange, browserOf mono: String) async throws -> MonoBrowser {
        var browser = try await browser(of: mono)
        switch change {
        case .enabled(let on): browser.enabled = on
        case .profile(let id): browser.profileId = id; browser.profileName = browser.profiles.first { $0.id == id }?.name ?? id
        case .trust(let trust): browser.trust = trust
        case .block(let site): browser.blocked.append(site)
        case .unblock(let site): browser.blocked.removeAll { $0 == site }
        case .allow(let site): browser.allowed.append(site)
        case .disallow(let site): browser.allowed.removeAll { $0 == site }
        }
        return browser
    }

    public func reset(mono: String, deleteFiles: Bool) async throws {
        openChats.filter { $0.ref.id == mono }.forEach { $0.items = []; $0.isNew = true }
    }

    public func turnOnFullAccess(mono: String) async throws {}
}
