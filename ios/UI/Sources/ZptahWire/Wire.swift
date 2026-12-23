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
    }

    /// `workspace.list`
    public static func workspace(_ json: Object) -> Workspace {
        var result = Workspace()
        let projects = Dictionary(objects(json["projects"]).compactMap { project in string(project["id"]).map { ($0, string(project["name"]) ?? "") } }, uniquingKeysWith: { first, _ in first })

        for json in objects(json["monos"]) {
            guard let id = string(json["id"]), let name = string(json["name"]) else { continue }
            let status = string(json["status"])
            let unread = number(json["unread"]).map { Int($0) } ?? 0
            let activity: MonoSummary.Activity = status == "needs-you" ? .needsYou : status == "working" ? .working : unread > 0 ? .unread(unread) : .idle
            let last = string(json["lastMessage"]).map(oneLine).flatMap { $0.isEmpty ? nil : $0 }
            let mono = MonoSummary(id: id, name: name, look: look(json), line: status == "working" ? "Working…" : last ?? "No messages yet", activity: activity, at: date(json["lastActiveAt"]))
            result.monos.append(mono)
            if activity == .needsYou {
                result.inbox.append(.waiting(.init(kind: .approval, chat: mono.chat, title: name, subtitle: "Needs you")))
            }
        }
        for json in objects(json["sessions"]) {
            guard let id = string(json["id"]) else { continue }
            let title = string(json["title"]) ?? "Session"
            let waiting = string(json["waiting"])
            let target = (json["target"] as? Object).flatMap { string($0["kind"]) }
            let session = SessionSummary(
                id: id, title: title,
                project: string(json["projectId"]).flatMap { projects[$0] } ?? "",
                place: target == "codespace" || target == "sandbox" ? "cloud" : string(json["branch"]) ?? "",
                // The computer does not say whether a quiet session finished or failed.
                status: waiting != nil ? .needsYou : json["busy"] as? Bool == true ? .working : .idle,
                at: date(json["updatedAt"]) ?? .distantPast
            )
            if let waiting {
                let isQuestion = waiting == "question"
                result.inbox.append(.waiting(.init(kind: isQuestion ? .question : .approval, chat: session.chat, title: title, subtitle: [session.project, isQuestion ? "Question" : "Approval"].filter { !$0.isEmpty }.joined(separator: " · "))))
            }
            // What a Mono started belongs to that Mono; the list shows the user's own sessions.
            if json["monoId"] == nil || json["monoId"] is NSNull { result.sessions.append(session) }
        }
        result.folders = objects(json["folders"]).compactMap { json in
            guard let id = string(json["id"]), let name = string(json["name"]) else { return nil }
            return SessionFolder(id: id, name: name, sessionIds: json["sessionIds"] as? [String] ?? [])
        }
        return result
    }

    /// The turns of a watch, in order. `speaker` is the Mono whose chat it is; a session has none.
    public static func chat(turns: [Object], speaker: MonoSummary?, now: Date, calendar: Calendar = .current) -> [ChatItem] {
        var result: [ChatItem] = []
        for turn in turns {
            guard let turnId = string(turn["id"]) else { continue }
            if let at = date(turn["stampAt"]) { result.append(ChatItem(id: "\(turnId)/day", .day(day(at, now: now, calendar: calendar)))) }
            for (index, item) in objects(turn["items"]).enumerated() {
                let id = "\(turnId)/\(string(item["id"]) ?? "")#\(index)"
                let text = string(item["text"]) ?? ""
                switch string(item["type"]) {
                case "user":
                    if !text.isEmpty { result.append(ChatItem(id: id, .user(text))) }
                    if let files = number(item["attachments"]), files > 0 { result.append(ChatItem(id: "\(id)/files", .notice(files == 1 ? "1 attachment" : "\(Int(files)) attachments", isError: false))) }
                case "header":
                    if let speaker {
                        result.append(ChatItem(id: "\(id)/who", .speaker(name: speaker.name, look: speaker.look, time: date(item["startedAt"]).map { $0.formatted(date: .omitted, time: .shortened) } ?? "")))
                    }
                    if let label = work(item) { result.append(ChatItem(id: id, .work(label, running: item["live"] as? Bool == true))) }
                case "work":
                    if item["live"] as? Bool == true, let phase = objects(item["phases"]).last.flatMap({ string($0["title"]) }) { result.append(ChatItem(id: id, .work(phase, running: true))) }
                case "text":
                    if !text.isEmpty { result.append(ChatItem(id: id, .text(text))) }
                case "notice":
                    if !text.isEmpty { result.append(ChatItem(id: id, .notice(text, isError: item["error"] as? Bool == true))) }
                case "document", "visual":
                    result.append(ChatItem(id: id, .notice("\(string(item["title"]) ?? "Document"). Open it on the computer or in the web app.", isError: false)))
                case "choices":
                    result.append(ChatItem(id: id, .notice((item["options"] as? [String] ?? []).joined(separator: " · "), isError: false)))
                case "sessions":
                    let titles = objects(item["sessions"]).compactMap { string($0["title"]) }
                    if !titles.isEmpty { result.append(ChatItem(id: id, .notice("Started: \(titles.joined(separator: ", "))", isError: false))) }
                default:
                    if !text.isEmpty { result.append(ChatItem(id: id, .notice(text, isError: false))) }
                }
            }
        }
        return result
    }

    /// `#rrggbb` and a mascot name; an older computer sends neither, and gets the first ones.
    public static func look(_ json: Object) -> MonoLook {
        MonoLook(string(json["mascot"]).flatMap(Mascot.init) ?? .ghost, string(json["color"]).flatMap { Color(hexString: $0) } ?? MonoLook.blue)
    }

    private static func work(_ header: Object) -> String? {
        if header["live"] as? Bool == true { return string(header["label"]) ?? "Working…" }
        let steps = objects(header["entries"]).reduce(0) { $0 + objects($1["steps"]).count }
        let elapsed = number(header["durationMs"]).map { "Worked for \(Format.elapsed(milliseconds: $0))" }
        let count = steps > 0 ? "\(steps) step\(steps == 1 ? "" : "s")" : nil
        let parts = [elapsed, count].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private static func day(_ date: Date, now: Date, calendar: Calendar) -> String {
        if calendar.isDate(date, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) { return "Yesterday" }
        return date.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
    }

    /// A message as one line: no line breaks and no `:emo[name]` picture tokens (web/app/src/features/monos/emoji.ts).
    static func oneLine(_ text: String) -> String {
        text.replacing(#/:emo\[[^\]\n]*\]/#, with: "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    private static func objects(_ value: Any?) -> [Object] { value as? [Object] ?? [] }
    private static func string(_ value: Any?) -> String? { value as? String }
    private static func number(_ value: Any?) -> Double? { (value as? NSNumber)?.doubleValue }
    /// Times are milliseconds since 1970.
    private static func date(_ value: Any?) -> Date? { number(value).flatMap { $0 > 0 ? Date(timeIntervalSince1970: $0 / 1000) : nil } }
}
