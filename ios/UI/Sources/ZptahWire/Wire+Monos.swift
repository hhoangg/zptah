import SwiftUI
import UIKit
import ZptahUI

/// The Mono pages: `mono.profile`, `mono.board`, `mono.actionLog` and `mono.browserSettings`.
extension Wire {
    /// `mono.profile`. `today` and `calendar` place the dates.
    public static func monoDetails(_ json: Object, now: Date, calendar: Calendar = .current) -> MonoDetails {
        var details = MonoDetails()
        let state = string(json["state"])
        details.working = state == "working"
        details.needsYou = state == "needs-you"
        details.about = string(json["status"]) ?? ""
        if let today = json["today"] as? Object {
            let changed = (number(today["additions"]) ?? 0) + (number(today["deletions"]) ?? 0)
            details.stats = [
                .init(count(today["merged"]), "Merged today"),
                .init("+\(Int(changed))", "Lines today"),
                .init(count(today["sessions"]), "Sessions today"),
            ]
        }
        if let contributions = json["contributions"] as? Object {
            details.contributions = (contributions["levels"] as? [NSNumber] ?? []).map { min(max($0.intValue, 0), 4) }
            details.streak = Int(number(contributions["streak"]) ?? 0)
        }
        details.actions = objects(json["quickActions"]).compactMap { action in
            guard let id = string(action["id"]), let name = string(action["name"]) else { return nil }
            return .init(id: id, name: name, note: oneLine(string(action["prompt"]) ?? ""))
        }
        details.habits = objects(json["habits"]).compactMap { habit($0, now: now, calendar: calendar) }
        details.documents = objects(json["documents"]).compactMap { document in
            guard let id = string(document["id"]) else { return nil }
            let kind = string(document["kind"]) ?? ""
            let visual = kind == "html" || kind == "visual"
            let when = date(document["updatedAt"]).map { day($0, now: now, calendar: calendar) }
            let what = visual ? "visual card" : string(document["summary"]).map(oneLine).flatMap { $0.isEmpty ? nil : $0 }
            return .init(id: id, title: string(document["title"]) ?? "Untitled", note: [when, what].compactMap { $0 }.joined(separator: " · "), isVisual: visual)
        }
        if let nightly = json["nightlyCheck"] as? Bool, nightly { details.playbookNote = "Nightly check on" }
        details.heartbeatMinutes = number(json["heartbeatMinutes"]).map { Int($0) }
        if let intervals = json["heartbeatIntervals"] as? [NSNumber] { details.heartbeatIntervals = intervals.map(\.intValue) }
        details.acceptsPeerMessages = json["acceptPeerMessages"] as? Bool
        details.hardRules = objects(json["hardRules"]).compactMap { rule in
            guard let id = string(rule["id"]), let title = string(rule["title"]) else { return nil }
            return .init(id: id, title: title, note: string(rule["enforced"]) ?? "")
        }
        if let browser = json["browser"] as? Object, let enabled = browser["enabled"] as? Bool {
            details.browserLabel = enabled ? string(browser["trustLabel"]) ?? "On" : "Off"
        }
        if let files = json["resetFiles"] as? Object, files["supported"] as? Bool == true { details.resetFilesLabel = string(files["label"]) }
        return details
    }

    /// The sessions a Mono started, which the user's own list leaves out.
    public static func monoSessions(_ workspace: Object, mono: String) -> [SessionSummary] {
        let projects = Dictionary(objects(workspace["projects"]).compactMap { project in string(project["id"]).map { ($0, string(project["name"]) ?? "") } }, uniquingKeysWith: { first, _ in first })
        return objects(workspace["sessions"]).filter { string($0["monoId"]) == mono }.compactMap { session($0, projects: projects) }
    }

    private static func count(_ value: Any?) -> String { "\(Int(number(value) ?? 0))" }

    /// "14:05"
    private static func clock(_ date: Date, calendar: Calendar) -> String {
        let parts = calendar.dateComponents([.hour, .minute], from: date)
        return String(format: "%d:%02d", parts.hour ?? 0, parts.minute ?? 0)
    }

    static func habit(_ json: Object, now: Date, calendar: Calendar) -> MonoDetails.Habit? {
        guard let id = string(json["id"]), let name = string(json["name"]) else { return nil }
        let enabled = json["enabled"] as? Bool == true
        let running = json["running"] as? Bool == true
        let schedule = string(json["schedule"]) ?? ""
        // The computer words the next run as "14:05 · in 3h".
        let when = string(json["when"])
        var habit = MonoDetails.Habit(
            id: id, name: name, subtitle: schedule, schedule: schedule,
            value: running ? "Running" : enabled ? when.map { "Next \($0.components(separatedBy: " · ").first ?? $0)" } : "Paused",
            instructions: string(json["instructions"]) ?? ""
        )
        habit.paused = !enabled
        habit.running = running
        habit.nextRun = enabled ? when : nil
        habit.runs = objects(json["runs"]).enumerated().compactMap { index, run in
            guard let at = date(run["at"]) else { return nil }
            let error = string(run["error"])
            let outcome = string(run["outcome"]) ?? ""
            let report = (error ?? string(run["report"])).map(oneLine) ?? outcome
            return .init(
                id: "\(index)", title: "\(day(at, now: now, calendar: calendar)), \(clock(at, calendar: calendar))", note: report,
                failed: error != nil || outcome == "failed" || outcome == "error",
                duration: number(run["durationMs"]).map { Format.elapsed(milliseconds: $0) } ?? ""
            )
        }
        if let last = date(json["lastRunAt"]) {
            habit.lastRun = [day(last, now: now, calendar: calendar), habit.runs.first.map { "took \($0.duration)" } ?? clock(last, calendar: calendar)].joined(separator: ", ")
        }
        return habit
    }

    /// `mono.board` and the answer of `mono.boardUpdate`.
    public static func board(_ json: Object, calendar: Calendar = .current) -> MonoBoard {
        let tasks: [MonoTask] = objects(json["items"]).compactMap { item in
            guard let id = string(item["id"]), let title = string(item["title"]) else { return nil }
            let state = string(item["state"]) ?? "todo"
            let priority = string(item["priority"]).flatMap(MonoTask.Priority.init) ?? .normal
            let needsUser = item["needsUser"] as? Bool == true
            let lane: MonoTask.Lane = state == "done" || state == "dropped" ? .closed : needsUser ? .needsYou : state == "doing" ? .doing : state == "waiting" ? .waiting : .todo
            var parts: [String] = []
            if needsUser { parts.append("Waiting for you") } else if let on = string(item["waitingOn"]) { parts.append("Waits on \(on)") }
            if let check = string(item["checkAt"]) { parts.append("check \(check.replacingOccurrences(of: "T", with: " "))") }
            if priority != .normal { parts.append("\(priority.rawValue) priority") }
            if lane == .closed { parts.append(state.capitalized) }
            let notes = objects(item["notes"]).compactMap { note -> MonoTask.Note? in
                guard let body = string(note["body"]) else { return nil }
                let by = string(note["by"]) == "user" ? "You" : string(note["by"]) == "habit" ? "Habit run" : "Mono"
                return .init(byline: [by, date(note["at"]).map { clock($0, calendar: calendar) }].compactMap { $0 }.joined(separator: " · "), body: body)
            }
            let line = parts.isEmpty ? "Normal priority" : parts.joined(separator: " · ")
            return MonoTask(id: id, title: title, lane: lane, priority: priority, line: line.prefix(1).uppercased() + line.dropFirst(), notes: notes)
        }
        return MonoBoard(tasks: tasks, open: Int(number(json["open"]) ?? 0), closed: Int(number(json["closed"]) ?? 0))
    }

    /// `mono.actionLog`
    public static func log(_ json: Object, now: Date, calendar: Calendar = .current) -> MonoLogPage {
        let entries: [MonoLogEntry] = objects(json["entries"]).compactMap { entry in
            guard let id = number(entry["seq"]).map({ Int($0) }), let what = string(entry["what"]), let at = date(entry["at"]) else { return nil }
            let outcome = string(entry["outcome"]) ?? ""
            let who = string(entry["approverLabel"]) ?? "No approval needed"
            return MonoLogEntry(
                id: id, day: day(at, now: now, calendar: calendar), what: what, why: string(entry["why"]),
                meta: "\(who) · \(clock(at, calendar: calendar))", outcome: string(entry["outcomeLabel"]) ?? outcome.capitalized,
                tone: outcome == "done" ? .done : outcome == "failed" || outcome == "refused" ? .bad : .plain
            )
        }
        let choices = { (value: Any?) in
            objects(value).compactMap { choice -> MonoLogChoice? in
                guard let id = string(choice["id"]), let label = string(choice["label"]) else { return nil }
                return MonoLogChoice(id: id, label: label)
            }
        }
        return MonoLogPage(entries: entries, more: json["more"] as? Bool == true, classes: choices(json["classes"]), outcomes: choices(json["outcomes"]))
    }

    /// `mono.browserSettings` and the answer of `mono.browserUpdate`; `activity` comes from `mono.profile`.
    public static func browser(_ json: Object, activity: [Object] = [], calendar: Calendar = .current) -> MonoBrowser? {
        guard let setting = json["setting"] as? Object, let enabled = setting["enabled"] as? Bool else { return nil }
        let steps = activity.compactMap { row -> MonoBrowser.Step? in
            guard let at = date(row["at"]) else { return nil }
            let tool = string(row["tool"]) ?? ""
            let words = [string(row["summary"]), string(row["site"])].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
            return .init(icon: tool.contains("fill") || tool.contains("type") ? "edit" : "file", text: words.isEmpty ? tool : words, time: clock(at, calendar: calendar))
        }
        return MonoBrowser(
            enabled: enabled, profileId: string(setting["profileId"]) ?? "", profileName: string(setting["profileName"]) ?? "",
            trust: string(setting["trust"]).flatMap(BrowserTrust.init) ?? .readOnly,
            blocked: setting["blockedOrigins"] as? [String] ?? [], allowed: setting["allowedOrigins"] as? [String] ?? [],
            profiles: objects(json["profiles"]).compactMap { profile in
                guard let id = string(profile["id"]), let name = string(profile["name"]) else { return nil }
                return .init(id: id, name: name)
            },
            activity: steps, fullAutoWarning: string(json["fullAutoWarning"]) ?? ""
        )
    }

    /// The fields of `mono.update` for one change. Projects, names and looks only: never anything that widens access.
    public static func updateParams(_ change: MonoChange) -> Object {
        switch change {
        case .name(let name): ["name": String(name.prefix(40))]
        case .look(let look): ["mascot": look.mascot.rawValue, "color": hex(look.color)]
        case .heartbeat(let minutes): ["heartbeatMinutes": minutes]
        case .acceptsPeerMessages(let on): ["acceptPeerMessages": on]
        case .subsessions(let harness, let model): ["subsessions": ["harness": harness, "model": model]]
        case .subsessionsInherit: ["subsessions": NSNull()]
        case .addProject(let id): ["addProject": id]
        case .removeProject(let id): ["removeProject": id]
        }
    }

    /// The fields of `mono.browserUpdate` for one change.
    public static func browserParams(_ change: MonoBrowserChange) -> Object {
        switch change {
        case .enabled(let on): ["enabled": on]
        case .profile(let id): ["profileId": id]
        case .trust(let trust): ["trust": trust.rawValue]
        case .block(let site): ["addBlocked": [site]]
        case .unblock(let site): ["removeBlocked": [site]]
        case .allow(let site): ["addAllowed": [site]]
        case .disallow(let site): ["removeAllowed": [site]]
        }
    }

    static func hex(_ color: Color) -> String {
        var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0, alpha: CGFloat = 0
        UIColor(color).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return String(format: "#%02x%02x%02x", Int((red * 255).rounded()), Int((green * 255).rounded()), Int((blue * 255).rounded()))
    }
}
