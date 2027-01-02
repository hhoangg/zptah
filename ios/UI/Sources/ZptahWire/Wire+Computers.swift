import Foundation
import ZptahUI

/// The computers of the account (web/protocol/src/api.ts) and their health (methods.ts).
public extension Wire {
    /// A row of the computer list. `shown` is what is known of the one on screen.
    static func computer(id: String, name: String, os: String?, online: Bool, lastSeen: Date?, shown: (status: Computer.Status, monos: [MonoSummary], sessions: [SessionSummary])?, now: Date) -> ComputerCard {
        // Neither a laptop nor a desktop is told apart by the system's name.
        let form: ComputerCard.Form = os?.lowercased().hasPrefix("linux") == true ? .server : .desktop
        if let shown {
            let state: ComputerCard.State = switch shown.status {
            case .online: .online
            case .reconnecting, .connecting: .reconnecting
            case .offline, .noRelay: .offline
            }
            let word = state == .online ? "Online" : state == .reconnecting ? "Reconnecting…" : "Offline"
            var parts = [word]
            if state == .online {
                let working = shown.sessions.filter { $0.status == .working }.count
                if !shown.monos.isEmpty { parts.append(shown.monos.count == 1 ? "1 Mono" : "\(shown.monos.count) Monos") }
                if working > 0 { parts.append("\(working) working") }
            }
            return ComputerCard(id: id, name: name, form: form, state: state, note: parts.joined(separator: " · "), brief: "Shown now · \(word)", shown: true)
        }
        let seen = lastSeen.map { "last seen \(moment($0, now: now))" }
        return ComputerCard(
            id: id, name: name, form: form, state: online ? .online : .offline,
            note: online ? "Online" : ["Offline", seen].compactMap { $0 }.joined(separator: " · "),
            brief: online ? "Online" : seen.map { $0.prefix(1).uppercased() + $0.dropFirst() } ?? "Offline"
        )
    }

    /// "9:12", "yesterday 18:20", "3 Dec".
    static func moment(_ date: Date, now: Date, calendar: Calendar = .current) -> String {
        let time = date.formatted(date: .omitted, time: .shortened)
        if calendar.isDate(date, inSameDayAs: now) { return time }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) { return "yesterday \(time)" }
        return date.formatted(.dateTime.day().month(.abbreviated))
    }

    /// `GET /api/desktops/:id/peers`, with what `chief.machines` last read about each. A revoked link is left out.
    static func peers(_ peers: [Object], machines: [Object], now: Date) -> [LinkedPeer] {
        peers.compactMap { peer in
            guard let id = string(peer["peerId"]), let role = string(peer["role"]) else { return nil }
            // The list was asked for one end: the other one is the peer.
            let other = role == "primary" ? "executor" : "primary"
            guard let desktopId = string(peer["\(other)DesktopId"]), let name = string(peer["\(other)Name"]) else { return nil }
            let state: LinkedPeer.State
            switch string(peer["state"]) {
            case "confirmed": state = .confirmed
            case "pending": state = .pending
            default: return nil
            }
            let machine = machines.first { string($0["id"]) == desktopId || string($0["id"]) == id }
            let asOf = machine.flatMap { number($0["snapshotAgeMs"]) }.map { moment(now.addingTimeInterval(-$0 / 1000), now: now) }
            let monos: [MonoSummary] = objects(machine?["monos"]).compactMap { json in
                guard let id = string(json["monoId"]), let name = string(json["name"]) else { return nil }
                return MonoSummary(id: id, name: name, look: look([:]), line: string(json["status"]).map(oneLine) ?? "", activity: .idle, at: nil)
            }
            return LinkedPeer(id: id, desktopId: desktopId, name: name, state: state, canCommand: string(peer["permission"]) == "control", asOf: asOf, monos: monos)
        }
    }

    /// `host.health`, one row for each session with its processes added up.
    static func health(_ json: Object, titles: [String: String], responseMs: Int?) -> ComputerHealth {
        let memory = json["memory"] as? Object
        var order: [String] = []
        var sessions: [String: (names: [String], bytes: Double)] = [:]
        for process in objects(json["processes"]) {
            guard let id = string(process["sessionId"]), let name = string(process["name"]), let bytes = number(process["memoryBytes"]) else { continue }
            if sessions[id] == nil { order.append(id) }
            sessions[id, default: ([], 0)].names.append(name)
            sessions[id]?.bytes += bytes
        }
        let processes = order.compactMap { id -> ComputerHealth.Process? in
            guard let found = sessions[id] else { return nil }
            var seen = Set<String>()
            let names = found.names.filter { seen.insert($0).inserted }.prefix(3).joined(separator: ", ")
            let count = found.names.count > 1 ? "\(found.names.count) processes · " : ""
            return .init(id: id, title: titles[id] ?? "A session", note: count + names, bytes: found.bytes)
        }.sorted { $0.bytes > $1.bytes }
        let high = json["highUsage"] as? Object
        return ComputerHealth(
            cpuPercent: number(json["cpuPercent"]), usedBytes: memory.flatMap { number($0["usedBytes"]) }, totalBytes: memory.flatMap { number($0["totalBytes"]) },
            load: (json["load"] as? [Any])?.compactMap { number($0) } ?? [], responseMs: responseMs,
            reasons: high?["active"] as? Bool == true ? high?["reasons"] as? [String] ?? [] : [], processes: processes
        )
    }
}
