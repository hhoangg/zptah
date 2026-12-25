import SwiftUI
import ZptahUI

/// Turns the JSON of the computer (web/protocol) into what the screens show. Pure, so the tests run without a link.
/// A field that is missing or unknown is left out; nothing is guessed.
public enum Wire {
    public typealias Object = [String: Any]

    public struct Workspace {
        public var monos: [MonoSummary] = []
        public var sessions: [SessionSummary] = []
        public var folders: [SessionFolder] = []
        public var inbox: [InboxItem] = []
        public var projects: [ProjectSummary] = []
        /// `nil` when the Chief is off, or this phone sees only some of the projects.
        public var chief: MonoSummary?
    }

    /// `workspace.list`
    public static func workspace(_ json: Object) -> Workspace {
        var result = Workspace()
        let projects = Dictionary(objects(json["projects"]).compactMap { project in string(project["id"]).map { ($0, string(project["name"]) ?? "") } }, uniquingKeysWith: { first, _ in first })

        result.projects = objects(json["projects"]).compactMap { project in
            string(project["id"]).map { ProjectSummary(id: $0, name: string(project["name"]) ?? "", branch: string(project["branch"])) }
        }

        result.chief = chief(json["chief"] as? Object)
        for json in objects(json["monos"]) {
            guard let id = string(json["id"]), let name = string(json["name"]) else { continue }
            let status = string(json["status"])
            let unread = number(json["unread"]).map { Int($0) } ?? 0
            let activity: MonoSummary.Activity = status == "needs-you" ? .needsYou : status == "working" ? .working : unread > 0 ? .unread(unread) : .idle
            let last = string(json["lastMessage"]).map(oneLine).flatMap { $0.isEmpty ? nil : $0 }
            let mono = MonoSummary(id: id, name: name, look: look(json), line: status == "working" ? "Working…" : last ?? "No messages yet", activity: activity, at: date(json["lastActiveAt"]))
            result.monos.append(mono)
            if activity == .needsYou {
                result.inbox.append(.waiting(.init(kind: .approval, chat: mono.chat, title: name, subtitle: "Needs you", at: mono.at)))
            }
        }
        for json in objects(json["sessions"]) {
            guard let session = session(json, projects: projects) else { continue }
            let title = session.title
            if let waiting = string(json["waiting"]) {
                let isQuestion = waiting == "question"
                result.inbox.append(.waiting(.init(kind: isQuestion ? .question : .approval, chat: session.chat, title: title, subtitle: [session.project, isQuestion ? "Question" : "Approval"].filter { !$0.isEmpty }.joined(separator: " · "), at: date(json["updatedAt"]))))
            }
            // What a Mono started belongs to that Mono; the list shows the user's own sessions.
            if json["monoId"] == nil || json["monoId"] is NSNull { result.sessions.append(session) }
        }
        result.folders = objects(json["folders"]).compactMap { json in
            guard let id = string(json["id"]), let name = string(json["name"]) else { return nil }
            return SessionFolder(id: id, name: name, sessionIds: json["sessionIds"] as? [String] ?? [], projectId: string(json["projectId"]) ?? "")
        }
        return result
    }

    /// One session card. `projects` names them by id.
    static func session(_ json: Object, projects: [String: String]) -> SessionSummary? {
        guard let id = string(json["id"]) else { return nil }
        let target = (json["target"] as? Object).flatMap { string($0["kind"]) }
        let cloud = target == "codespace" || target == "sandbox" ? target : nil
        var session = SessionSummary(
            id: id, title: string(json["title"]) ?? "Session",
            project: string(json["projectId"]).flatMap { projects[$0] } ?? "",
            place: cloud != nil ? "cloud" : string(json["branch"]) ?? "",
            // The computer does not say whether a quiet session finished or failed.
            status: string(json["waiting"]) != nil ? .needsYou : json["busy"] as? Bool == true ? .working : .idle,
            at: date(json["updatedAt"]) ?? .distantPast,
            context: context(json)
        )
        session.projectId = string(json["projectId"]) ?? ""
        session.branch = string(json["branch"]) ?? ""
        session.worktreePath = string(json["worktreePath"])
        session.agent = string(json["harness"])
        session.cloudKind = cloud
        return session
    }

    /// `#rrggbb` and a mascot name; an older computer sends neither, and gets the first ones.
    public static func look(_ json: Object) -> MonoLook {
        MonoLook(string(json["mascot"]).flatMap(Mascot.init) ?? .ghost, string(json["color"]).flatMap { Color(hexString: $0) } ?? MonoLook.blue)
    }

    static func day(_ date: Date, now: Date, calendar: Calendar) -> String {
        if calendar.isDate(date, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) { return "Yesterday" }
        return date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
    }

    /// A message as one line: no line breaks and no `:emo[name]` picture tokens (web/app/src/features/monos/emoji.ts).
    static func oneLine(_ text: String) -> String {
        text.replacing(#/:emo\[[^\]\n]*\]/#, with: "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    static func objects(_ value: Any?) -> [Object] { value as? [Object] ?? [] }
    static func string(_ value: Any?) -> String? { value as? String }
    static func number(_ value: Any?) -> Double? { (value as? NSNumber)?.doubleValue }
    /// Times are milliseconds since 1970.
    static func date(_ value: Any?) -> Date? { number(value).flatMap { $0 > 0 ? Date(timeIntervalSince1970: $0 / 1000) : nil } }
}
