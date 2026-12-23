import SwiftUI
import ZptahUI

/// The Chief: the `chief` key of `workspace.list`, `chief.profile`, `chief.proposals` and `chief.machines`.
extension Wire {
    static func chief(_ json: Object?) -> MonoSummary? {
        guard let json, json["enabled"] as? Bool == true else { return nil }
        let waiting = Int(number(json["openCount"]) ?? 0)
        let status = string(json["status"]) ?? "idle"
        let line = waiting > 0 ? "\(waiting) \(waiting == 1 ? "command waits" : "commands wait") for you" : status == "working" ? "Working…" : "Ready"
        let activity: MonoSummary.Activity = waiting > 0 || status == "needs-you" ? .needsYou : status == "working" ? .working : .idle
        return MonoSummary(id: Chief.id, name: string(json["name"]) ?? "Chief", look: look(json), line: line, activity: activity, at: nil)
    }

    /// `chief.profile`; `nil` when the Chief is off.
    public static func chiefProfile(_ json: Object) -> ChiefProfile? {
        guard json["enabled"] as? Bool == true else { return nil }
        let harness = json["harness"] as? Object ?? [:]
        let status = ["working": "Working", "needs-you": "Needs you"][string(json["status"]) ?? ""] ?? "Idle"
        return ChiefProfile(
            name: string(json["name"]) ?? "Chief", look: look(json), status: status,
            allowsSend: json["allowWebSend"] as? Bool == true, tellsWhenDelivered: json["notifyOnDelivery"] as? Bool == true,
            runsWithTitle: "Agent", runsWith: string(harness["line"]) ?? "", model: string(harness["model"])
        )
    }

    public static func chiefCommands(_ json: Object) -> ChiefCommands {
        ChiefCommands(
            proposals: objects(json["proposals"]).compactMap(chiefProposal),
            openCount: Int(number(json["openCount"]) ?? 0), allowsSend: json["allowWebSend"] as? Bool == true
        )
    }

    public static func chiefProposal(_ json: Object) -> ChiefProposal? {
        guard let id = string(json["id"]), let instruction = json["instruction"] as? String, let route = json["route"] as? Object else { return nil }
        let via = string(route["type"]) == "viaMono" ? string(route["monoName"]) : nil
        let state = string(json["state"]) ?? "unknown"
        let open = json["open"] as? Bool == true
        let reason = string(json["reason"])
        let notes = (json["notes"] as? [String] ?? []).compactMap { note in
            switch note {
            case "sessionBusy": "Waits for the current turn."
            case "monoBusy": "\(via ?? "The Mono") is busy and will take it after its current turn."
            case "cloudAsleep": "Waking the cloud sandbox costs money."
            case "queuePaused": "The session's queue is paused, so it waits until you resume it."
            default: nil
            }
        }
        let note: String? = switch state {
        case "queuedInSession": "Waits for the current turn."
        case "queuedAtMono": "Waits for \(via ?? "the Mono")."
        case "refused": reason.map { "The computer refused it: \($0)" }
        case "failed": reason
        default: open && !notes.isEmpty ? notes.joined(separator: " ") : nil
        }
        let remote = [json["desktopId"], route["desktopId"]].contains { string($0) != nil }
        return ChiefProposal(
            id: id, via: via, startsSession: string(json["kind"]) == "start", sessionNumber: number(json["sessionNumber"]).map { Int($0) },
            sessionTitle: string(json["sessionTitle"]) ?? "", project: string(json["project"]) ?? "", instruction: instruction,
            note: note, state: state, open: open, remote: remote
        )
    }

    /// `chief.machines`. A state this app does not know reads as offline, never as connected.
    public static func chiefMachines(_ json: Object, now: Date, calendar: Calendar = .current) -> [ChiefMachine] {
        objects(json["machines"]).compactMap { machine in
            guard let id = string(machine["id"]), let name = string(machine["name"]) else { return nil }
            let ago = { (key: String) in number(machine[key]).map { now.addingTimeInterval(-$0 / 1000) } }
            let state: (String, ChiefMachine.Tone) = switch string(machine["state"]) ?? "" {
            case "connected": machine["canCommand"] as? Bool == true ? ("Can command", .good) : ("Read only", .neutral)
            case "pending": ("Pending", .warning)
            case "revoked": ("Revoked", .bad)
            default: ("Offline", .neutral)
            }
            let note: String
            if string(machine["state"]) == "connected" {
                note = ago("snapshotAgeMs").map { "Monos as of \(Format.age($0, now: now)) ago" } ?? "No roster yet"
            } else {
                note = ago("lastSeenAgeMs").map { "Last seen \(Format.age($0, now: now)) ago" } ?? "Not seen yet"
            }
            let monos = objects(machine["monos"]).compactMap { mono -> ChiefMachine.RemoteMono? in
                guard let monoId = string(mono["monoId"]), let monoName = string(mono["name"]) else { return nil }
                let status = string(mono["status"]) ?? ""
                let projects = objects(mono["projects"]).compactMap { string($0["name"]) }.joined(separator: ", ")
                return .init(id: monoId, name: monoName, line: projects.isEmpty ? status.capitalized : projects, working: status == "working")
            }
            let sessions = objects(machine["rows"]).compactMap { row -> ChiefMachine.Session? in
                guard let number = number(row["sessionId"]) else { return nil }
                let place = [string(row["project"]), string(row["branch"])].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
                return .init(
                    id: "\(Int(number))", title: string(row["title"]) ?? "Untitled", place: place, busy: row["busy"] as? Bool == true,
                    age: date(row["updatedAt"]).map { Format.age($0, now: now) } ?? ""
                )
            }
            return ChiefMachine(id: id, name: name, note: note, state: state.0, tone: state.1, monos: monos, sessions: sessions)
        }
    }

    /// The fields of `chief.update` for one change.
    public static func chiefParams(_ change: ChiefChange) -> Object {
        switch change {
        case .name(let name): ["name": String(name.prefix(40))]
        case .look(let look): ["mascot": look.mascot.rawValue, "color": hex(look.color), "emoji": NSNull()]
        case .model(let model): ["model": model.map { $0 as Any } ?? NSNull()]
        case .tellsWhenDelivered(let on): ["notifyOnDelivery": on]
        }
    }
}
