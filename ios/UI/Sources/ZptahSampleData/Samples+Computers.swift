import Foundation
import ZptahUI

/// The states of part 3.3, and what the sample computers answer.
extension SampleBackend: ComputersBackend {
    func showComputers(_ screen: String) -> Bool {
        /// The computer cannot be reached: the last data, as the design's offline Home draws it.
        func saved(_ status: Computer.Status) {
            store.computer.status = status
            store.savedAt = Samples.ago(minutes: 4)
            store.monos = Samples.savedMonos
            store.sessions = Samples.savedSessions
        }
        func nothingYet() {
            store.monos = []
            store.sessions = []
            store.inbox = []
            store.loaded = false
        }
        func page(_ routes: ComputersRoute...) { store.path = routes.map(AppStore.Route.computers) }
        switch screen {
        case "s07", "s148":
            store.monos = Samples.searchMonos
            store.sessions = Samples.searchSessions
            store.searchDraft = screen == "s07" ? "login" : "invoice"
            page(.search)
        case "s09": saved(.offline)
        case "s10": saved(.reconnecting)
        case "s11": saved(.noRelay)
        case "s13":
            nothingYet()
            store.noComputers = true
        case "s19":
            store.computers = Samples.computers
            store.peers = Samples.peers
            page(.list)
        case "s20": page(.health)
        case "s25":
            nothingYet()
            store.computer.status = .connecting
        case "s145":
            store.computers = Samples.switchable
            store.sessionSheet = .switchComputer
        case "s146": page(.tooOld(computer: false))
        case "s147": page(.tooOld(computer: true))
        case "s149":
            nothingYet()
            store.loadFailed = true
        case "s150": page(.edit(computer: Samples.studio))
        case "s151":
            store.computers = Samples.computers
            store.peers = Samples.peers
            page(.list, .linked(peer: Samples.peers[0].id))
        case "s152":
            var office = Samples.peers[0]
            office.asOf = nil
            office.monos = []
            store.computers = Samples.computers
            store.peers = [office]
            page(.list, .linked(peer: office.id))
            store.sessionSheet = .revokeLink(office)
        case "s153":
            store.computers = [Samples.computers[0]]
            store.linkable = [Samples.switchable[0], Samples.linkTarget, Samples.computers[1]]
            store.peers = [Samples.peers[0]]
            page(.list)
            store.sessionSheet = .linkComputer
        default: return false
        }
        return true
    }

    public var canPair: Bool { true }
    public var canManageLinks: Bool { true }

    public func loadComputers() async {
        if store.computers.isEmpty {
            store.computers = Samples.computers
            store.peers = Samples.peers
        }
    }

    public func show(computer id: String) { store.toast = "Sample data has one computer" }

    public func health() async throws -> ComputerHealth { Samples.health }

    public func look(of id: String) -> ComputerLook { looks[id] ?? ComputerLook(name: "Studio Mac", color: "#459cf7", avatar: .emoji("💻")) }

    public func save(_ look: ComputerLook, of id: String) async throws {
        looks[id] = look
        if id == Samples.studio { store.computer.name = look.name }
        if let at = store.computers.firstIndex(where: { $0.id == id }) { store.computers[at].name = look.name }
    }

    public func revoke(_ peer: LinkedPeer) async throws { store.peers.removeAll { $0.id == peer.id } }

    public func link(_ desktopId: String) async throws { store.toast = "Sample data links nothing" }
}

extension Samples {
    static let studio = "sample-studio"

    static let savedMonos = [
        MonoSummary(id: pixel.id, name: "Pixel", look: ghost, line: "Wants to run npm install", activity: .needsYou, at: ago(minutes: 4)),
        MonoSummary(id: "sample-relay", name: "Relay", look: MonoLook(.robot, MonoLook.blue), line: "The build is green on main", activity: .idle, at: ago(minutes: 12)),
        MonoSummary(id: atlas.id, name: "Atlas", look: MonoLook(.cat, MonoLook.green), line: "Your research notes are ready", activity: .idle, at: ago(minutes: 24)),
    ]

    static let savedSessions = [
        session("login", "Fix flaky login test", "storefront", "fix/login-timeout", .working, 4),
        session("notes", "Write release notes", "notes-app", "main", .done, 22),
        session("dates", "Upgrade the date picker", "storefront", "chore/dates", .idle, 60),
        session("orders", "Import old orders", "infra", "main", .done, 120),
        session("copy", "Checkout copy", "storefront", "main", .done, 180),
    ]

    static let searchMonos = [MonoSummary(id: pixel.id, name: "Pixel", look: ghost, line: "Fixed the login timeout yesterday", activity: .idle, at: ago(minutes: 60 * 24))]

    static let searchSessions = [
        session("login", "Fix flaky login test", "storefront", "fix/login-timeout", .working, 2),
        session("login-copy", "Login page copy", "storefront", "main", .done, 60 * 48),
    ]

    static func card(_ id: String, _ name: String, _ form: ComputerCard.Form, _ state: ComputerCard.State, _ note: String, _ brief: String? = nil, shown: Bool = false) -> ComputerCard {
        ComputerCard(id: id, name: name, form: form, state: state, note: note, brief: brief, shown: shown)
    }

    static let computers = [
        card(studio, "Studio Mac", .laptop, .online, "Online · 3 Monos · 2 working", "Shown now · Online", shown: true),
        card("sample-office", "Office PC", .desktop, .offline, "Offline · last seen yesterday"),
        card("sample-build", "build-box", .server, .reconnecting, "Reconnecting…"),
    ]

    static let switchable = [
        card(studio, "Studio Mac", .laptop, .online, "Shown now · Online", shown: true),
        card("sample-build", "build-box", .server, .online, "Online · 1 session working"),
        card("sample-office", "Office PC", .desktop, .offline, "Last seen yesterday"),
        card("sample-home", "Home server", .server, .waiting, "Waiting for confirmation there"),
        card("sample-old", "Old laptop", .laptop, .revoked, "Access revoked"),
    ]

    static let linkTarget = card("sample-build", "build-box", .server, .online, "Online")

    static let peers = [
        LinkedPeer(id: "sample-peer-office", desktopId: "sample-office", name: "Office PC", state: .confirmed, canCommand: false, asOf: "yesterday 18:20", monos: [
            MonoSummary(id: "sample-ledger", name: "Ledger", look: MonoLook(.frog, MonoLook.teal), line: "Paused the nightly check", activity: .idle, at: ago(minutes: 60 * 24)),
        ]),
        LinkedPeer(id: "sample-peer-build", desktopId: "sample-build", name: "build-box", state: .confirmed, canCommand: true, asOf: "9:12"),
    ]

    static let health: ComputerHealth = {
        let gigabyte = 1_073_741_824.0
        return ComputerHealth(cpuPercent: 34, cores: 8, usedBytes: 30.1 * gigabyte, totalBytes: 32 * gigabyte, load: [6.2, 4.8, 3.9], responseMs: 38, reasons: ["memory"], processes: [
            .init(id: "dates", title: "Upgrade the date picker", note: "6 build jobs", bytes: 7.4 * gigabyte),
            .init(id: "login", title: "Fix flaky login test", note: "Test runner", bytes: 3.6 * gigabyte),
            .init(id: "notes", title: "Write release notes", note: "Browser preview", bytes: 1.2 * gigabyte),
        ])
    }()
}
