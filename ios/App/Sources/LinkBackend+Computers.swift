import Foundation
import ZptahUI
import ZptahWire

/// Part 3.3 on the real link: the account's computers, their names and looks, links and health.
extension LinkBackend: ComputersBackend {
    /// Pairing and linking need a passkey check, which this app cannot do without the Apple developer program.
    var canPair: Bool { false }
    var canManageLinks: Bool { false }

    func loadComputers() async {
        await model.loadDesktops()
        show(cards: model.desktops)
        guard let current = model.currentDesktop else { return }
        if model.confirmed, let machines = try? await model.request("chief.machines", [:]) { chiefMachines = machines["machines"] as? [[String: Any]] ?? [] }
        if let peers = try? await model.api.peers(current.id) {
            let linked = Wire.peers(peers, machines: chiefMachines, now: Date())
            if store.peers != linked { store.peers = linked }
        }
    }

    private func show(cards desktops: [Desktop]) {
        let cards = desktops.map { desktop in
            Wire.computer(
                id: desktop.id, name: desktop.name, os: desktop.os, online: desktop.online, lastSeen: desktop.lastSeenAt,
                shown: desktop.id == model.currentDesktop?.id ? (store.computer.status, store.monos, store.sessions) : nil, now: Date()
            )
        }
        if store.computers != cards { store.computers = cards }
    }

    func show(computer id: String) {
        guard let desktop = model.desktops.first(where: { $0.id == id }) else { store.toast = "That computer is not in your account any more"; return }
        model.switchTo(desktop)
    }

    func health() async throws -> ComputerHealth {
        guard model.confirmed, model.desktopOnline else { throw BackendError("\(store.computer.name) cannot be reached now") }
        let capabilities = model.desktopState["capabilities"] as? [String]
        if capabilities.map({ !$0.contains("hostHealth") }) == true { throw BackendError("Update zptah on \(store.computer.name) to see this") }
        let start = Date()
        let json = try await model.request("host.health", [:])
        let titles = Dictionary(store.sessions.map { ($0.id, $0.title) }, uniquingKeysWith: { first, _ in first })
        return Wire.health(json, titles: titles, responseMs: Int((Date().timeIntervalSince(start) * 1000).rounded()))
    }

    func look(of id: String) -> ComputerLook {
        guard let desktop = model.desktops.first(where: { $0.id == id }) else { return ComputerLook(name: store.computer.name) }
        let avatar: ComputerLook.Avatar = switch desktop.avatarKind {
        case "emoji": desktop.emoji.map { .emoji($0) } ?? .initials
        case "image": .keptImage
        default: .initials
        }
        return ComputerLook(name: desktop.name, color: desktop.color, avatar: avatar)
    }

    func save(_ look: ComputerLook, of id: String) async throws {
        let avatar: Any? = if look.avatar == self.look(of: id).avatar { nil } else {
            switch look.avatar {
            case .initials: NSNull()
            case .emoji(let emoji): ["kind": "emoji", "emoji": emoji]
            case .image(let data): ["kind": "image", "mime": "image/jpeg", "data": data.base64EncodedString()]
            case .keptImage: nil
            }
        }
        let name = look.name.trimmingCharacters(in: .whitespacesAndNewlines)
        try await model.api.updateDesktop(id, name: name, color: look.color, avatar: avatar)
        if id == model.currentDesktop?.id { store.computer.name = name }
        await model.loadDesktops()
        // The header takes the name from the computer that is open.
        if let saved = model.desktops.first(where: { $0.id == id }), id == model.currentDesktop?.id { model.renamed(saved) }
    }

    func revoke(_ peer: LinkedPeer) async throws { throw BackendError("Do this in the web app") }
    func link(_ desktopId: String) async throws { throw BackendError("Do this in the web app") }
}
