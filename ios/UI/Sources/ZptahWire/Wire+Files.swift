import Foundation
import ZptahUI

extension Wire {
    /// What every project call names: the project, and the worktree when the session works in one.
    public static func projectParams(_ ref: ProjectRef) -> Object {
        var params: Object = ["projectId": ref.projectId]
        if let path = ref.worktreePath { params["worktreePath"] = path }
        return params
    }

    /// The reply of `project.files`, folders first.
    public static func projectEntries(_ json: Object) -> [ProjectEntry] {
        let entries = objects(json["entries"]).compactMap { item in
            string(item["name"]).map { ProjectEntry(name: $0, isDirectory: item["isDir"] as? Bool ?? false, ignored: item["ignored"] as? Bool ?? false) }
        }
        return entries.filter(\.isDirectory) + entries.filter { !$0.isDirectory }
    }

    /// The reply of `project.search`.
    public static func fileMatches(_ json: Object) -> [FileMatch] {
        objects(json["results"]).compactMap { string($0["path"]).map(FileMatch.init) }
    }

    /// The reply of `project.file`; `nil` without its text.
    public static func projectFileContent(_ json: Object) -> ProjectFile? {
        guard let path = string(json["path"]), let text = string(json["text"]) else { return nil }
        let highlighted = json["highlighted"] as? Object
        let runs = (highlighted?["lines"] as? [Any]).map { codeRuns($0, palette: highlighted?["palette"]) }
        return ProjectFile(path: path, text: text, truncated: json["truncated"] as? Bool ?? false, runs: runs)
    }

    /// Lines of `[text, palette index]` pairs.
    static func codeRuns(_ lines: [Any], palette: Any?) -> [[CodeRun]] {
        let colors = (palette as? [String] ?? []).map(codeColor)
        return lines.map { line in
            (line as? [[Any]] ?? []).compactMap { pair in
                guard pair.count == 2, let text = pair[0] as? String, let index = (pair[1] as? NSNumber)?.intValue else { return nil }
                return CodeRun(text, colors.indices.contains(index) ? colors[index] : nil)
            }
        }
    }

    /// `#rrggbb`. The highlighter's plain colour becomes the app's own.
    static func codeColor(_ text: String) -> UInt32? {
        guard text.count == 7, text.first == "#", let value = UInt32(text.dropFirst(), radix: 16), value != 0xD4D4D4 else { return nil }
        return value
    }

    /// The status letters of the reply of `project.changes`, by path.
    public static func changeMarks(_ json: Object) -> [String: String] {
        var marks: [String: String] = [:]
        for file in objects(json["files"]) {
            guard let path = string(file["relative"]) else { continue }
            marks[path] = switch string(file["status"]) {
            case "added": "A"
            case "deleted": "D"
            case "untracked": "U"
            default: "M"
            }
        }
        return marks
    }
}
