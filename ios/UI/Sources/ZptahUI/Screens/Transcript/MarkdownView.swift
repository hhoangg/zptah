import SwiftUI

/// Markdown as the app draws it, in a chat and in the document reader.
struct MarkdownView: View {
    let text: String
    /// The reader sets the body softer than a chat does.
    var color: Color = Tone.text
    var onDiagram: ((String) -> Void)?

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(MarkdownBlock.parse(text).enumerated()), id: \.offset) { _, block in view(block) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private func view(_ block: MarkdownBlock) -> some View {
        switch block {
        case .heading(let level, let text):
            Text(Self.inline(text)).type(level <= 2 ? .title : .headline)
                .padding(.top, 6)
                .accessibilityAddTraits(.isHeader)
        case .paragraph(let text):
            Text(Self.inline(text)).type(.body, color).textSelection(.enabled)
        case .item(let marker, let depth, let text):
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Text(marker).type(.body, Tone.muted)
                Text(Self.inline(text)).type(.body, color).textSelection(.enabled)
            }
            .padding(.leading, 4 + CGFloat(depth) * 16)
        case .code(let language, let code):
            if language == "mermaid", let onDiagram {
                OpenCard(icon: .diagram, title: "Diagram", note: "Tap to open") { onDiagram(code) }
            } else {
                CodeBlock(text: code)
            }
        case .quote(let text):
            HStack(spacing: 10) {
                Capsule().fill(Tone.rail).frame(width: 3)
                Text(Self.inline(text)).type(.body, Tone.muted)
            }
            .fixedSize(horizontal: false, vertical: true)
        case .table(let rows):
            ScrollView(.horizontal, showsIndicators: false) {
                Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 6) {
                    ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                        GridRow {
                            ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                                Text(Self.inline(cell)).type(index == 0 ? .metaMedium : .meta, index == 0 ? Tone.muted : color)
                            }
                        }
                        if index == 0 { Rectangle().fill(Tone.border).frame(height: 1).gridCellUnsizedAxes(.horizontal) }
                    }
                }
                .padding(12)
            }
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
        case .rule:
            Rectangle().fill(Tone.border).frame(height: 1)
        }
    }

    /// Bold, italics, code and links; a bare web address becomes a link too.
    static func inline(_ text: String) -> AttributedString {
        var result = (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(text)
        let plain = String(result.characters)
        if plain.contains("://"), let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue) {
            for match in detector.matches(in: plain, range: NSRange(plain.startIndex..., in: plain)) {
                guard let url = match.url, let found = Range(match.range, in: plain) else { continue }
                let lower = result.index(result.startIndex, offsetByCharacters: plain.distance(from: plain.startIndex, to: found.lowerBound))
                let upper = result.index(lower, offsetByCharacters: plain.distance(from: found.lowerBound, to: found.upperBound))
                if result[lower..<upper].link == nil { result[lower..<upper].link = url }
            }
        }
        return result
    }
}
