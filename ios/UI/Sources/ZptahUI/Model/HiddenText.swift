import Foundation

/// Untrusted provider text made safe to approve: bidi controls, invisible characters and blank padding are turned into
/// visible marks, so nothing of a command can hide from the person who allows it. The rules of the web app's
/// `features/approvals/text.ts`.
public enum HiddenText {
    public struct Segment: Hashable, Sendable {
        public var text: String
        /// A mark this app made up, such as "<U+202E>".
        public var isMark: Bool
        public init(text: String, isMark: Bool) {
            self.text = text
            self.isMark = isMark
        }
    }

    public static let maxDetail = 8000
    public static let maxLabel = 300

    private static func isBlank(_ scalar: Unicode.Scalar) -> Bool {
        scalar == "\t" || scalar.properties.generalCategory == .spaceSeparator
            || [0x115F, 0x1160, 0x3164, 0xFFA0, 0x2800].contains(scalar.value)
    }

    private static func isHidden(_ scalar: Unicode.Scalar) -> Bool {
        if scalar == "\n" || scalar == "\t" || scalar == " " { return false }
        switch scalar.properties.generalCategory {
        case .control, .format, .lineSeparator, .paragraphSeparator, .spaceSeparator: return true
        default: break
        }
        switch scalar.value {
        case 0x115F, 0x1160, 0x3164, 0xFFA0, 0x2800, 0x034F, 0x17B4, 0x17B5, 0x180B, 0x180C, 0x180D, 0x180F, 0xFE00...0xFE0F, 0xE0100...0xE01EF: return true
        default: return false
        }
    }

    public static func segments(_ raw: String, max: Int = maxDetail) -> [Segment] {
        let normalized = raw.replacingOccurrences(of: "\r\n", with: "\n")
        var scalars: [Unicode.Scalar] = []
        var length = 0
        for scalar in normalized.unicodeScalars {
            length += scalar.utf16.count
            if length > max { break }
            scalars.append(scalar)
        }
        var out: [Segment] = []
        var plain = String.UnicodeScalarView()
        func flush() {
            if !plain.isEmpty { out.append(Segment(text: String(plain), isMark: false)); plain = .init() }
        }
        func mark(_ text: String) {
            flush()
            out.append(Segment(text: text, isMark: true))
        }
        var index = 0
        while index < scalars.count {
            let scalar = scalars[index]
            if scalar == "\n" {
                // Three or more blank lines in a row.
                var end = index, lines = 0
                var probe = index + 1
                while probe < scalars.count, scalars[probe] == "\n" || isBlank(scalars[probe]) {
                    if scalars[probe] == "\n" { lines += 1; end = probe }
                    probe += 1
                }
                if lines >= 3 {
                    plain.append("\n")
                    mark("[\(lines - 1) blank lines]")
                    plain.append("\n")
                    index = end + 1
                    continue
                }
            }
            if isBlank(scalar) {
                var end = index
                while end < scalars.count, isBlank(scalars[end]) { end += 1 }
                if end - index >= 40 {
                    mark("[\(end - index) spaces]")
                    index = end
                    continue
                }
            }
            if isHidden(scalar) {
                mark("<U+" + String(format: "%04X", scalar.value) + ">")
            } else {
                plain.append(scalar)
            }
            index += 1
        }
        flush()
        return out
    }

    /// One line: hidden characters marked, white space collapsed.
    public static func label(_ raw: String) -> [Segment] {
        var parts = segments(raw.split(whereSeparator: { $0 == " " || $0 == "\n" || $0 == "\t" || $0 == "\r\n" }).joined(separator: " "), max: maxLabel)
        if raw.utf16.count > maxLabel { parts.append(Segment(text: "…", isMark: true)) }
        return parts.isEmpty ? [Segment(text: "Approval needed", isMark: false)] : parts
    }

    /// The same as text, for places that take no marks in color: a button, a notification.
    public static func line(_ raw: String) -> String { plain(label(raw)) }

    /// A name from the computer (a file, a branch, a vault entry): hidden and direction-changing characters are marked,
    /// spaces stay as they are.
    public static func name(_ raw: String) -> String { plain(segments(raw, max: maxLabel)) + (isCut(raw, max: maxLabel) ? "…" : "") }

    /// Whether showing `raw` leaves some of it out.
    public static func isCut(_ raw: String, max: Int = maxDetail) -> Bool { raw.replacingOccurrences(of: "\r\n", with: "\n").utf16.count > max }

    /// Code in the order it is written and run. Without this, right-to-left letters turn the words around them, so a
    /// command could read differently from what it does (`bidi-override` in the web app's ApprovalCard).
    public static func inCodeOrder(_ segments: [Segment]) -> [Segment] {
        guard segments.contains(where: { $0.text.unicodeScalars.contains(where: isRightToLeft) }) else { return segments }
        // An override ends with its line.
        let lines = segments.map { Segment(text: $0.text.replacingOccurrences(of: "\n", with: "\n\u{202D}"), isMark: $0.isMark) }
        return [Segment(text: "\u{202D}", isMark: false)] + lines
    }

    private static func isRightToLeft(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x0590...0x08FF, 0xFB1D...0xFDFF, 0xFE70...0xFEFC, 0x10800...0x10FFF, 0x1E800...0x1EFFF: true
        default: false
        }
    }

    public static func plain(_ segments: [Segment]) -> String { segments.map(\.text).joined() }
}
