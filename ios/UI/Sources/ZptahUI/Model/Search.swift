import Foundation

/// What a page of Settings is, so Settings and Search list the same pages.
struct SettingsPage: Identifiable, Hashable {
    /// The page `upcoming` opens.
    let title: String
    let icon: IconName
    /// What the search calls it, and other words that find it.
    var search: String
    var words: [String] = []
    var searchIcon: IconName?
    var id: String { title }

    static let notifications = SettingsPage(title: "Notifications", icon: .bell, search: "Notifications", words: ["alerts"])
    static let usage = SettingsPage(title: "Accounts and usage", icon: .chart, search: "Accounts and usage", words: ["limit", "model"])
    static let vault = SettingsPage(title: "Vault", icon: .key, search: "Vault", words: ["password"])
    static let cloud = SettingsPage(title: "Cloud", icon: .cloud, search: "Cloud", words: ["sandbox", "codespace"])
    static let devices = SettingsPage(title: "Devices and access", icon: .phone, search: "Devices and access")
    static let appearance = SettingsPage(title: "Appearance", icon: .palette, search: "Appearance", words: ["theme"])
    static let profile = SettingsPage(title: "Profile and security", icon: .account, search: "Security", words: ["profile", "passkey", "login", "sign in"], searchIcon: .shield)
    static let connected = SettingsPage(title: "Stay connected", icon: .location, search: "Stay connected", words: ["background"])
    static let invites = SettingsPage(title: "Invites", icon: .link, search: "Invites")
    static let bug = SettingsPage(title: "Report a bug", icon: .bug, search: "Report a bug")

    static let all = [notifications, usage, vault, cloud, devices, appearance, profile, connected, invites, bug]
}

/// A search of the names this phone already has: nothing is asked of the computer.
struct SearchResults {
    var monos: [MonoSummary] = []
    var sessions: [SessionSummary] = []
    var projects: [ProjectSummary] = []
    var pages: [SettingsPage] = []

    var isEmpty: Bool { monos.isEmpty && sessions.isEmpty && projects.isEmpty && pages.isEmpty }

    enum Scope: String, CaseIterable { case all = "All", monos = "Monos", sessions = "Sessions", projects = "Projects" }

    init(_ query: String, scope: Scope, monos: [MonoSummary], sessions: [SessionSummary], projects: [ProjectSummary]) {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !query.isEmpty else { return }
        func matches(_ text: String) -> Bool { text.range(of: query, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
        if scope == .all || scope == .monos { self.monos = monos.filter { matches($0.name) || matches($0.line) } }
        if scope == .all || scope == .sessions { self.sessions = sessions.filter { matches($0.title) }.sorted { $0.at > $1.at } }
        if scope == .all || scope == .projects { self.projects = projects.filter { matches($0.name) } }
        if scope == .all { pages = SettingsPage.all.filter { matches($0.search) || $0.words.contains(where: matches) } }
    }
}
