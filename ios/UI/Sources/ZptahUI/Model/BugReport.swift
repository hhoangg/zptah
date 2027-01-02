import Foundation

/// A report as it leaves the phone. Everything in it goes through `redact` first (web/app/src/features/bugReport).
public struct BugReport: Equatable, Sendable {
    public struct Diagnostics: Equatable, Sendable {
        public var app: String
        public var desktop: String
        public var link: String
        public var errors: [String]

        public init(app: String, desktop: String, link: String, errors: [String] = []) {
            self.app = app
            self.desktop = desktop
            self.link = link
            self.errors = errors
        }
    }

    public var what: String
    public var diagnostics: Diagnostics
    public var includesErrors: Bool

    public init(what: String, diagnostics: Diagnostics, includesErrors: Bool) {
        self.what = what
        self.diagnostics = diagnostics
        self.includesErrors = includesErrors
    }

    private var errorLines: String { includesErrors ? diagnostics.errors.joined(separator: "\n") : "" }

    /// What the preview shows and a Mono gets as a draft.
    public var text: String {
        var text = "What went wrong\n\(what.trimmingCharacters(in: .whitespacesAndNewlines))\n\nApp      \(diagnostics.app)\nDesktop  \(diagnostics.desktop)\nLink     \(diagnostics.link)"
        if !errorLines.isEmpty { text += "\n\nRecent errors\n\(errorLines)" }
        return Self.redact(text)
    }

    static let longestURL = 6500

    /// The new-issue page of the public repository, with the form filled in.
    public var issueURL: URL? {
        let actual = Self.redact(what.trimmingCharacters(in: .whitespacesAndNewlines))
        let title = String(actual.split(separator: "\n").first.map { $0.prefix(80) } ?? "Bug report from a phone")
        var body = String(actual.prefix(3000))
        var logs = String(Self.redact(errorLines).suffix(3000))
        while true {
            var parts = URLComponents(string: "https://github.com/hhoangg/zptah/issues/new")
            parts?.queryItems = [("template", "bug_report.yml"), ("title", title), ("version", diagnostics.desktop), ("os-version", diagnostics.app), ("actual", body), ("logs", logs)]
                .filter { !$0.1.isEmpty }.map { URLQueryItem(name: $0.0, value: Self.redact($0.1)) }
            guard let url = parts?.url else { return nil }
            if url.absoluteString.count <= Self.longestURL || (body.isEmpty && logs.isEmpty) { return url }
            if !logs.isEmpty { logs = String(logs.suffix(logs.count / 2)) } else { body = String(body.prefix(body.count / 2)) }
        }
    }

    /// Removes what looks like a secret, an e-mail address or a home folder. Not a promise: the preview is there to be read.
    public static func redact(_ text: String) -> String {
        rules.reduce(text) { text, rule in
            rule.0.stringByReplacingMatches(in: text, range: NSRange(text.startIndex..., in: text), withTemplate: rule.1)
        }
    }

    private static let rules: [(NSRegularExpression, String)] = [
        (#"([a-z][a-z0-9+.-]*://)[^\s/@]+@"#, "$1[removed]@"),
        (#"(bearer\s+)[A-Za-z0-9._~+/=-]+"#, "$1[removed]"),
        (#"("(?:[A-Za-z_-]*(?:token|secret|password|passwd|api_?key|authorization|cookie))"\s*:\s*)"(?:[^"\\]|\\.)*""#, "$1\"[removed]\""),
        (#"\b([A-Za-z0-9_]*(?:TOKEN|SECRET|PASSWORD|PASSWD|API_?KEY)[A-Za-z0-9_]*\s*[=:]\s*)("[^"]*"|'[^']*'|[^\s"',;]+)"#, "$1[removed]"),
        (#"([?&](?:access_token|token|key|secret|password|code|sig|signature|auth)=)[^&\s#]+"#, "$1[removed]"),
        (#"\b(?:github_pat_|ghp_|gho_|ghs_|ghu_|glpat-|sk-|dckr_pat_|dckr_oat_|xox[abprs]-)[A-Za-z0-9_-]{8,}"#, "[removed]"),
        (#"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+"#, "[removed]"),
        (#"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"#, "[e-mail removed]"),
        (#"(?:/Users/|/home/)[^/\s"':]+"#, "~"),
        (#"[A-Za-z]:\\Users\\[^\\\s"':]+"#, "~"),
    ].compactMap { pattern, replacement in
        (try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive])).map { ($0, replacement) }
    }
}
