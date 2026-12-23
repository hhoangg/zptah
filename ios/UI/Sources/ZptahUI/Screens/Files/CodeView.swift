import SwiftUI

/// Numbered lines in a fixed-width font, in the colours the computer sends.
struct CodeView: View {
    let lines: [[CodeRun]]
    var wraps = true

    var body: some View {
        Group {
            if wraps {
                rows
            } else {
                ScrollView(.horizontal, showsIndicators: false) { rows }
            }
        }
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
    }

    private var rows: some View {
        let digits = max(2, String(lines.count).count)
        return LazyVStack(alignment: .leading, spacing: 5) {
            ForEach(Array(lines.enumerated()), id: \.offset) { index, runs in
                HStack(alignment: .top, spacing: 12) {
                    Text(String(index + 1).leftPadded(digits)).type(.codeSmall, Tone.muted).fixedSize().accessibilityHidden(true)
                    Text(Self.line(runs)).type(.codeSmall).textSelection(.enabled)
                        .fixedSize(horizontal: !wraps, vertical: true)
                }
            }
        }
        .padding(.horizontal, 12)
    }

    static func line(_ runs: [CodeRun]) -> AttributedString {
        var line = AttributedString()
        for run in runs {
            var piece = AttributedString(run.text)
            if let color = run.color { piece.foregroundColor = Color(hex: color) }
            line += piece
        }
        // An empty line still takes its height.
        return line.characters.isEmpty ? AttributedString(" ") : line
    }
}

private extension String {
    func leftPadded(_ width: Int) -> String { String(repeating: " ", count: max(0, width - count)) + self }
}
