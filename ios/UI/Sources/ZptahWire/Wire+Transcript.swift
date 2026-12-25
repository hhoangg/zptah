import Foundation
import ZptahUI

/// The turns of a conversation (web/app/src/features/transcript/turnItems.ts) and the documents and files a chat opens.
public extension Wire {
    /// The turns of a watch, in order. `speaker` is the Mono whose chat it is; a session has none.
    static func chat(turns: [Object], speaker: MonoSummary?, ref: ChatRef? = nil, now: Date, calendar: Calendar = .current) -> [ChatItem] {
        let ref = ref ?? speaker?.chat ?? ChatRef(.session, id: "", title: "")
        var result: [ChatItem] = []
        for (position, turn) in turns.enumerated() {
            guard let turnId = string(turn["id"]) else { continue }
            if let at = date(turn["stampAt"]) { result.append(ChatItem(id: "\(turnId)/day", .day(day(at, now: now, calendar: calendar)))) }
            let items = objects(turn["items"])
            let header = items.first { string($0["type"]) == "header" }
            let live = header?["live"] as? Bool == true
            let steps = steps(of: items)
            // Only the last error of the last turn can stop the reader; older ones stay a line.
            let failed = position == turns.count - 1 ? items.lastIndex { string($0["type"]) == "notice" && $0["error"] as? Bool == true } : nil

            for (index, item) in items.enumerated() {
                let itemId = string(item["id"]) ?? ""
                let id = "\(turnId)/\(itemId)#\(index)"
                let text = string(item["text"]) ?? ""
                switch string(item["type"]) {
                case "user":
                    if !text.isEmpty { result.append(ChatItem(id: id, .user(text))) }
                    if let files = number(item["attachments"]), files > 0 { result.append(ChatItem(id: "\(id)/files", .notice(files == 1 ? "1 attachment" : "\(Int(files)) attachments", isError: false))) }
                case "header":
                    if let speaker {
                        result.append(ChatItem(id: "\(id)/who", .speaker(name: speaker.name, look: speaker.look, time: date(item["startedAt"]).map { $0.formatted(date: .omitted, time: .shortened) } ?? "")))
                    }
                    if live {
                        let started = date(item["startedAt"])
                        let title = string(item["label"]) ?? started.map { "Working for \(Format.elapsed(milliseconds: now.timeIntervalSince($0) * 1000))" } ?? "Working…"
                        result.append(ChatItem(id: id, steps.isEmpty ? .work(title, running: true) : .live(LiveWork(title: title, steps: steps))))
                    } else if failed == nil, let label = workLabel(item, steps: steps) {
                        result.append(ChatItem(id: id, .work(label, running: false, detail: activity(turn: turn, header: item, label: label, steps: steps, calendar: calendar))))
                    }
                case "work":
                    // With a header, its phases are part of the header's list.
                    if header == nil, item["live"] as? Bool == true, let phase = objects(item["phases"]).last.flatMap({ string($0["title"]) }) { result.append(ChatItem(id: id, .work(phase, running: true))) }
                case "text":
                    if !text.isEmpty { result.append(ChatItem(id: id, .text(text))) }
                case "notice":
                    if text.isEmpty { continue }
                    if index == failed {
                        if let elapsed = header.flatMap({ number($0["durationMs"]) }) ?? number(turn["durationMs"]) {
                            result.append(ChatItem(id: "\(id)/stopped", .stopped("Stopped after \(Format.elapsed(milliseconds: elapsed))")))
                        }
                        result.append(ChatItem(id: id, .failure(failure(text))))
                    } else {
                        result.append(ChatItem(id: id, .notice(text, isError: item["error"] as? Bool == true)))
                    }
                case "document":
                    guard let documentId = string(item["documentId"]) else { continue }
                    let title = string(item["title"]) ?? "Document"
                    let byline = speaker.map { "Document by \($0.name)" }
                    result.append(ChatItem(id: id, .document(DocumentCard(ref: DocumentRef(chat: ref, documentId: documentId, title: title, byline: byline), note: "Document"))))
                case "visual":
                    let title = string(item["title"]) ?? "Visual"
                    if let tree = visual(item["tree"]) {
                        result.append(ChatItem(id: id, .visual(VisualCard(turnId: turnId, itemId: itemId, documentId: string(item["documentId"]), tree: tree))))
                    } else {
                        result.append(ChatItem(id: id, .notice("\(title). Open it on the computer.", isError: false)))
                    }
                case "choices":
                    let options = item["options"] as? [String] ?? []
                    if !options.isEmpty { result.append(ChatItem(id: id, .choices(options, chosen: string(item["chosen"])))) }
                case "sessions":
                    let sessions = objects(item["sessions"]).compactMap { json -> SessionCardNote? in
                        guard let sessionId = string(json["id"]), let title = string(json["title"]) else { return nil }
                        let state = ["working": "Working", "input": "Needs input", "draft": "Draft", "failed": "Failed", "stopped": "Stopped"][string(json["state"]) ?? ""] ?? "Done"
                        return SessionCardNote(chat: ChatRef(.session, id: sessionId, title: title), note: "Session started by \(speaker?.name ?? "a Mono") · \(state)")
                    }
                    if !sessions.isEmpty { result.append(ChatItem(id: id, .sessions(sessions))) }
                default:
                    // A type a newer computer added: its words if it has some.
                    if !text.isEmpty { result.append(ChatItem(id: id, .notice(text, isError: false))) }
                }
            }
        }
        return result
    }

    /// An error of the computer, worded for the phone (web/app/src/features/transcript/sessionError.ts).
    static func failure(_ text: String) -> Failure {
        if text.range(of: #"\bremoved provider account\b"#, options: [.regularExpression, .caseInsensitive]) != nil {
            return Failure(title: "Account unavailable", message: "The account used for this conversation has been removed.", accountGone: true)
        }
        return Failure(message: text)
    }

    /// `metrics` of a finished turn.
    static func metrics(_ turn: Object) -> TurnMetrics? {
        guard let json = turn["metrics"] as? Object else { return nil }
        let count = { (key: String) in number(json[key]).map { Int($0) } }
        let result = TurnMetrics(
            durationMs: number(turn["durationMs"]), inputTokens: count("inputTokens"), outputTokens: count("outputTokens"),
            cacheReadTokens: count("cacheReadTokens"), cacheWriteTokens: count("cacheWriteTokens"),
            cacheHitPercent: number(json["cacheHitPercent"]), finishedAt: date(turn["completedAt"])
        )
        let empty = result.cacheHitPercent == nil && [result.inputTokens, result.outputTokens, result.cacheReadTokens, result.cacheWriteTokens].allSatisfy { ($0 ?? 0) == 0 }
        return empty ? nil : result
    }

    /// The reply of `mono.document`.
    static func document(_ json: Object) -> DocumentContent {
        let body = string(json["body"]) ?? string(json["text"]) ?? string(json["content"]) ?? ""
        let kind = string(json["kind"]) ?? ""
        let tree = visual(json["tree"])
        var notice: String?
        if tree == nil {
            if kind == "html" || kind == "visual" { notice = string(json["treeError"]) ?? "This is a visual document. Open it on the computer to see it." }
            else if body.isEmpty { notice = "Open this document on the computer to read it." }
        }
        // About 200 words a minute, and only for text long enough to say.
        let words = body.split(whereSeparator: \.isWhitespace).count
        return DocumentContent(markdown: body, tree: tree, notice: notice, readMinutes: words >= 100 ? max(1, Int((Double(words) / 200).rounded())) : nil)
    }

    /// A visual's component tree (crates/monocode-core/src/visual/model.rs). Data only; a part this build does not
    /// know is kept as unsupported, so the rest still shows.
    static func visual(_ value: Any?, depth: Int = 0) -> VisualNode? {
        guard let json = value as? Object, let kind = string(json["kind"]), depth < 12 else { return nil }
        let label = string(json["label"]) ?? ""
        let handler = string(json["handler"]) ?? ""
        let number = { (key: String, fallback: Double) in Wire.number(json[key]) ?? fallback }
        let strings = { (key: String) in json[key] as? [String] ?? [] }
        let children = { objects(json["children"]).prefix(200).compactMap { visual($0, depth: depth + 1) } }
        switch kind {
        case "column": return .group(.column, children())
        case "row": return .group(.row, children())
        case "card": return .group(.card, children())
        case "grid": return .group(.grid(columns: Int(min(max(number("columns", 1), 1), 12))), children())
        case "text": return .text(string(json["text"]) ?? "", size: string(json["size"]) ?? "body", color: string(json["color"]) ?? "ink")
        case "stat": return .stat(label: label, value: string(json["value"]) ?? "", detail: string(json["detail"]), delta: string(json["delta"]), color: string(json["color"]) ?? "ink")
        case "table": return .table(columns: strings("columns"), rows: (json["rows"] as? [[String]] ?? []).prefix(200).map { $0 })
        case "chart":
            let series = objects(json["series"]).map { VisualNode.Series(label: string($0["label"]) ?? "", values: ($0["values"] as? [NSNumber] ?? []).prefix(400).map(\.doubleValue), color: string($0["color"])) }
            return .chart(type: string(json["chart_type"]) ?? "bar", series: series, labels: strings("labels"), height: number("height", 160))
        case "gauge": return .gauge(label: label, value: number("value", 0), min: number("min", 0), max: number("max", 100), unit: string(json["unit"]))
        case "donut":
            let slices = objects(json["slices"]).map { VisualNode.Slice(label: string($0["label"]) ?? "", value: Wire.number($0["value"]) ?? 0, color: string($0["color"])) }
            return .donut(slices: slices, label: string(json["label"]), value: string(json["value"]))
        case "progress": return .progress(label: label, value: number("value", 0), max: number("max", 100), detail: string(json["detail"]))
        case "button": return .button(label: label, handler: handler, disabled: json["disabled"] as? Bool == true)
        case "toggle": return .toggle(label: label, value: json["value"] as? Bool == true, handler: handler)
        case "input": return .input(label: label, value: string(json["value"]) ?? "", placeholder: string(json["placeholder"]), handler: handler)
        case "select": return .select(label: label, options: strings("options"), selected: Int(number("selected", 0)), handler: handler)
        case "slider": return .slider(label: label, value: number("value", 0), min: number("min", 0), max: number("max", 100), step: number("step", 1), handler: handler, prefix: "")
        case "tabs": return .tabs(labels: strings("labels"), selected: Int(number("selected", 0)), handler: handler)
        case "flow":
            guard let graph = json["graph"] as? Object else { return .unsupported(kind) }
            let nodes = objects(graph["nodes"]).prefix(120).compactMap { node -> FlowGraph.Node? in
                guard let id = string(node["id"]) else { return nil }
                return FlowGraph.Node(id: id, label: string(node["label"]) ?? id, shape: string(node["kind"]) == "decision" ? .decision : .box, color: string(node["color"]))
            }
            let edges = objects(graph["edges"]).prefix(400).compactMap { edge -> FlowGraph.Edge? in
                guard let from = string(edge["from"]), let to = string(edge["to"]) else { return nil }
                return FlowGraph.Edge(from: from, to: to, label: string(edge["label"]), dashed: edge["dashed"] as? Bool == true)
            }
            var seen: Set<String> = []
            return .flow(FlowGraph(horizontal: ["LR", "RL"].contains(string(graph["direction"])), nodes: nodes.filter { seen.insert($0.id).inserted }, edges: edges), title: string(json["title"]))
        default: return .unsupported(kind)
        }
    }

    // MARK: -

    /// The phases of a turn, folded in the header or still in work items, as one list.
    private static func steps(of items: [Object]) -> [WorkStepRow] {
        var rows: [WorkStepRow] = []
        for item in items {
            let phases: [Object] = switch string(item["type"]) {
            case "header": objects(item["entries"]).filter { string($0["type"]) != "prose" }
            case "work": objects(item["phases"])
            default: []
            }
            for phase in phases {
                let calls = objects(phase["steps"])
                guard let title = string(phase["title"]) ?? calls.last.flatMap({ string($0["label"]) }), !title.isEmpty else { continue }
                let kind: WorkStepRow.Kind = switch string(phase["kind"]) {
                case "research": .read
                case "edit": .edit
                case "run": .run
                case "agent": .agent
                default: .other
                }
                rows.append(WorkStepRow(id: "\(rows.count)/\(string(phase["id"]) ?? "")", kind: kind, label: title, failed: calls.contains { $0["failed"] as? Bool == true }))
            }
        }
        return rows
    }

    private static func callCount(_ header: Object) -> Int {
        objects(header["entries"]).reduce(0) { $0 + objects($1["steps"]).count }
    }

    private static func workLabel(_ header: Object, steps: [WorkStepRow]) -> String? {
        let calls = callCount(header)
        let count = calls > 0 ? calls : steps.count
        let elapsed = number(header["durationMs"]).map { "Worked for \(Format.elapsed(milliseconds: $0))" }
        let parts = [elapsed, count > 0 ? "\(count) step\(count == 1 ? "" : "s")" : nil].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private static func activity(turn: Object, header: Object, label: String, steps: [WorkStepRow], calendar: Calendar) -> ActivityDetail? {
        let metrics = metrics(turn)
        if steps.isEmpty, metrics == nil { return nil }
        var subtitle = date(header["startedAt"]).map { "Turn of \($0.formatted(date: .omitted, time: .shortened))" } ?? "One turn"
        if !steps.isEmpty { subtitle += " · \(steps.count) step\(steps.count == 1 ? "" : "s")" }
        let headline = label.components(separatedBy: " · ").first ?? label
        return ActivityDetail(subtitle: subtitle, headline: headline, steps: steps, metrics: metrics)
    }
}
