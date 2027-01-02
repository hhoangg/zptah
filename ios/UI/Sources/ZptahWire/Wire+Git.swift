import Foundation
import ZptahUI

extension Wire {
    /// The reply of `project.changes`.
    public static func projectChanges(_ json: Object) -> ProjectChanges {
        let files = objects(json["files"]).compactMap { item -> ChangedFile? in
            guard let path = string(item["relative"]) else { return nil }
            let palette = item["palette"]
            let lines = objects(item["lines"]).compactMap { line -> PatchLine? in
                guard let kind = string(line["kind"]).flatMap(PatchLine.Kind.init(rawValue:)) else { return nil }
                let runs = (line["runs"] as? [Any]).map { codeRuns([$0], palette: palette)[0] }
                // The diff of a CRLF file keeps the `\r` on its lines.
                let text = withoutReturn([CodeRun(string(line["text"]) ?? "")])
                return PatchLine(kind, "", old: number(line["oldNumber"]).map { Int($0) }, new: number(line["newNumber"]).map { Int($0) }, runs: runs.map(withoutReturn) ?? text)
            }
            return ChangedFile(
                path: path, status: string(item["status"]) ?? "modified",
                additions: Int(number(item["additions"]) ?? 0), deletions: Int(number(item["deletions"]) ?? 0),
                staged: item["staged"] as? Bool ?? false, unstaged: item["unstaged"] as? Bool ?? false,
                lines: lines, hidden: item["hidden"] as? Bool ?? false
            )
        }
        return ProjectChanges(branch: string(json["branch"]) ?? "", files: files)
    }

    /// The reply of `project.git`.
    public static func gitStatus(_ json: Object) -> GitStatus {
        let pr = (json["pr"] as? Object).flatMap { item -> GitStatus.PullRequest? in
            guard let count = number(item["number"]) else { return nil }
            return GitStatus.PullRequest(number: Int(count), url: string(item["url"]) ?? "")
        }
        let remote = json["remote"] as? Bool == true ? string(json["remoteName"]).flatMap { $0.isEmpty ? nil : $0 } ?? "origin" : ""
        func count(_ key: String) -> Int { Int(number(json[key]) ?? 0) }
        return GitStatus(
            branch: string(json["branch"]) ?? "", changedFiles: count("files"), remote: remote, upstream: json["upstream"] as? Bool ?? false,
            defaultBranch: string(json["defaultBranch"]) ?? "", ahead: count("ahead"), behind: count("behind"), aheadOfDefault: count("aheadOfDefault"),
            canGenerate: json["canGenerate"] as? Bool ?? true, pullRequest: pr, detached: json["detached"] as? Bool ?? false, head: string(json["head"])
        )
    }

    /// `project.gitAction`, with the project.
    public static func gitActionParams(_ ref: ProjectRef, _ action: GitAction, expected: GitExpectation? = nil) -> Object {
        var params = projectParams(ref)
        switch action {
        case .stage(let paths): params["action"] = "stage"; params["paths"] = paths
        case .unstage(let paths): params["action"] = "unstage"; params["paths"] = paths
        case .stageAll: params["action"] = "stageAll"
        case .unstageAll: params["action"] = "unstageAll"
        case .generate: params["action"] = "generate"
        case .commit(let message, let push):
            params["action"] = "commit"
            params["message"] = message.trimmingCharacters(in: .whitespacesAndNewlines)
            if push { params["push"] = true }
        case .sync: params["action"] = "sync"
        case .pullRequest: params["action"] = "pr"
        }
        // Only what leaves the tree as confirmed: staging and writing a message confirm nothing.
        if let expected {
            switch action {
            case .commit, .sync, .pullRequest:
                params["expectedBranch"] = expected.branch
                params["expectedHead"] = expected.head
            default: break
            }
        }
        return params
    }

    public static func gitReply(_ json: Object) -> GitReply {
        GitReply(pending: json["pending"] as? Bool ?? false, message: string(json["message"]), url: string(json["url"]).flatMap(GitStatus.webAddress))
    }
}
