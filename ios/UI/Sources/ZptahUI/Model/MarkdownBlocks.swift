import Foundation

/// The blocks of a Markdown text. Inline marks stay in the strings; `AttributedString` reads them.
public enum MarkdownBlock: Hashable, Sendable {
    case heading(level: Int, String)
    case paragraph(String)
    /// `marker` is "•" or "1."
    case item(marker: String, depth: Int, String)
    case code(language: String, String)
    case quote(String)
    case table([[String]])
    case rule

    public static func parse(_ text: String) -> [MarkdownBlock] {
        var blocks: [MarkdownBlock] = []
        var paragraph: [String] = []
        var lines = text.replacingOccurrences(of: "\r\n", with: "\n").split(separator: "\n", omittingEmptySubsequences: false).map(String.init)[...]
        func flush() {
            if !paragraph.isEmpty { blocks.append(.paragraph(paragraph.joined(separator: "\n"))) }
            paragraph = []
        }
        while let line = lines.popFirst() {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("```") || trimmed.hasPrefix("~~~") {
                flush()
                let fence = String(trimmed.prefix(3))
                let language = trimmed.dropFirst(3).trimmingCharacters(in: .whitespaces)
                var body: [String] = []
                while let next = lines.popFirst(), !next.trimmingCharacters(in: .whitespaces).hasPrefix(fence) { body.append(next) }
                blocks.append(.code(language: language, body.joined(separator: "\n")))
            } else if trimmed.isEmpty {
                flush()
            } else if let match = trimmed.wholeMatch(of: #/(#{1,6})\s+(.*)/#) {
                flush()
                blocks.append(.heading(level: match.1.count, String(match.2)))
            } else if ["---", "***", "___"].contains(trimmed) {
                flush()
                blocks.append(.rule)
            } else if let match = line.wholeMatch(of: #/(\s*)([-*+]|\d{1,3}[.)])\s+(.*)/#) {
                flush()
                let marker = String(match.2)
                blocks.append(.item(marker: marker.count == 1 && !(marker.first?.isNumber ?? false) ? "•" : marker, depth: min(match.1.count / 2, 3), String(match.3)))
            } else if trimmed.hasPrefix(">") {
                flush()
                var body = [trimmed.dropFirst().trimmingCharacters(in: .whitespaces)]
                while let next = lines.first?.trimmingCharacters(in: .whitespaces), next.hasPrefix(">") {
                    body.append(next.dropFirst().trimmingCharacters(in: .whitespaces))
                    lines = lines.dropFirst()
                }
                blocks.append(.quote(body.joined(separator: "\n")))
            } else if trimmed.hasPrefix("|"), trimmed.hasSuffix("|"), trimmed.count > 1 {
                flush()
                var rows = [cells(trimmed)]
                while let next = lines.first?.trimmingCharacters(in: .whitespaces), next.hasPrefix("|") {
                    let row = cells(next)
                    if !row.allSatisfy({ !$0.isEmpty && $0.allSatisfy { "-: ".contains($0) } }) { rows.append(row) }
                    lines = lines.dropFirst()
                }
                blocks.append(.table(rows))
            } else {
                paragraph.append(line)
            }
        }
        flush()
        return blocks
    }

    private static func cells(_ row: String) -> [String] {
        var inner = Substring(row)
        if inner.hasPrefix("|") { inner = inner.dropFirst() }
        if inner.hasSuffix("|") { inner = inner.dropLast() }
        return inner.split(separator: "|", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespaces) }
    }
}
