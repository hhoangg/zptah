import Foundation
import ZptahShared
import ZptahUI
import ZptahWire

/// What the widgets get out of one `workspace.list`: names, states and times. No message text.
enum WidgetReading {
    static func computer(id: String, name: String, online: Bool, savedAt: Date, json text: String) -> WidgetComputer {
        let json = JSON.object(text)
        let workspace = Wire.workspace(json)
        let sessions = workspace.sessions.map { session in
            let status: WidgetSession.Status = switch session.status {
            case .working: .working
            case .needsYou: .needsYou
            case .done: .done
            case .failed: .failed
            case .idle: .idle
            }
            return WidgetSession(id: session.id, title: session.title, project: session.project, status: status, at: session.at)
        }
        let needs: [WidgetNeed] = workspace.inbox.compactMap { item -> WidgetNeed? in
            guard case .waiting(let waiting) = item else { return nil }
            let mono = waiting.chat.kind == .mono
            let at = mono ? workspace.monos.first { $0.id == waiting.chat.id }?.at : workspace.sessions.first { $0.id == waiting.chat.id }?.at
            return WidgetNeed(id: waiting.chat.id, mono: mono, title: waiting.title, detail: waiting.subtitle, question: waiting.kind == .question, at: at)
        }
        let monos: [WidgetMono] = (json["monos"] as? [[String: Any]] ?? []).compactMap { mono -> WidgetMono? in
            guard let id = mono["id"] as? String, let name = mono["name"] as? String else { return nil }
            let hex = (mono["color"] as? String).flatMap { $0.count == 7 && $0.first == "#" ? UInt32($0.dropFirst(), radix: 16) : nil }
            return WidgetMono(id: id, name: name, mascot: mono["mascot"] as? String ?? "ghost", color: hex ?? 0x459CF7)
        }
        return WidgetComputer(id: id, name: name, online: online, savedAt: savedAt, needs: needs, sessions: sessions, monos: monos)
    }
}

extension ExtensionMirror {
    /// Takes one computer out of the ticket and the widgets, also before the list of computers was read.
    func forget(_ desktopId: String) {
        if var ticket = try? tickets.read(), ticket.computers.contains(where: { $0.id == desktopId }) {
            ticket.computers.removeAll { $0.id == desktopId }
            if ticket.lastDesktopId == desktopId { ticket.lastDesktopId = nil }
            write(ticket)
        }
        guard let folder else { return }
        let store = WidgetStore(folder: folder)
        guard var state = store.state() else { return }
        state.paired.removeAll { $0.id == desktopId }
        state.computers.removeAll { $0.id == desktopId }
        try? store.save(state)
        redraw()
    }

    /// Writes when something changed, or the kept reading is getting old; then the widgets are drawn again.
    func publish(paired: [WidgetPaired], reading: WidgetComputer?, offline: String?) {
        guard let folder else { return }
        let store = WidgetStore(folder: folder)
        let old = store.state()
        let state = WidgetStore.merged(old, paired: paired, reading: reading, offline: offline, options: store.options())
        guard Self.differs(old, state) else { return }
        do { try store.save(state) } catch { return }
        redraw()
    }

    /// A new time alone is worth a redraw only after five minutes.
    static func differs(_ old: WidgetState?, _ new: WidgetState) -> Bool {
        guard let old else { return true }
        var same = new
        for index in same.computers.indices {
            guard let before = old.computers.first(where: { $0.id == same.computers[index].id }) else { return true }
            if same.computers[index].savedAt.timeIntervalSince(before.savedAt) < 300 { same.computers[index].savedAt = before.savedAt }
        }
        return same.paired != old.paired || same.computers.sorted { $0.id < $1.id } != old.computers.sorted { $0.id < $1.id }
    }
}

extension AppModel {
    /// Only for a signed-in account, and only computers whose key is pinned here.
    func publishWidgets() {
        guard signedIn, desktopsRead else { return }
        let paired = desktops.filter { !prefs.lostAccess.contains($0.id) && ((try? secrets.pin($0.id)) ?? nil) != nil }.map {
            WidgetPaired(id: $0.id, name: $0.name, server: $0.os?.lowercased().hasPrefix("linux") == true)
        }
        var reading: WidgetComputer?
        var offline: String?
        if let current = currentDesktop, paired.contains(where: { $0.id == current.id }) {
            if confirmed, desktopOnline, let text = lastWorkspaceJson, let at = workspaceAt {
                reading = WidgetReading.computer(id: current.id, name: current.name, online: true, savedAt: at, json: text)
            } else if !desktopOnline {
                offline = current.id
            }
        }
        mirror.publish(paired: paired, reading: reading, offline: offline)
    }
}
