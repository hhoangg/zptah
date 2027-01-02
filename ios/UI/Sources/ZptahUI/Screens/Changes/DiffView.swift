import SwiftUI

/// One line of a diff: its number, its sign and its text on the colour of its kind.
struct PatchLineView: View {
    let line: PatchLine
    var wraps = true
    /// Not wrapped and nothing to scroll sideways in: a long line is cut short.
    var clips = false

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            Text((line.kind == .del ? line.oldNumber : line.newNumber).map(String.init) ?? "").type(.codeSmall, Tone.muted)
                .frame(minWidth: 26, alignment: .leading)
                .accessibilityHidden(true)
            Text(line.kind == .add ? "+" : line.kind == .del ? "-" : " ").type(.codeSmall, color).frame(width: 14, alignment: .leading)
            Text(line.text.isEmpty ? " " : HiddenText.plain(HiddenText.segments(line.text))).type(.codeSmall, color)
                .lineLimit(wraps ? nil : 1)
                .fixedSize(horizontal: !wraps && !clips, vertical: true)
        }
        .padding(.leading, 8)
        .padding(.vertical, 1.5)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(line.kind == .add ? Tone.successFill : line.kind == .del ? Tone.dangerFill : .clear)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(line.kind == .add ? "Added" : line.kind == .del ? "Removed" : "Unchanged"): \(line.text)")
    }

    private var color: Color {
        switch line.kind {
        case .add: Tone.success
        case .del: Tone.danger
        case .context, .hunk: Tone.soft
        }
    }
}

/// Changed lines with a little around them; longer unchanged stretches fold away.
enum DiffBlock: Equatable {
    case lines([PatchLine])
    case fold(id: Int, lines: [PatchLine])

    static func fold(_ lines: [PatchLine], context: Int = 2) -> [DiffBlock] {
        var visible = lines.map { $0.kind != .context }
        for (index, line) in lines.enumerated() where line.kind == .add || line.kind == .del {
            for near in max(0, index - context)...min(lines.count - 1, index + context) { visible[near] = true }
        }
        var blocks: [DiffBlock] = []
        var start = 0
        var folds = 0
        while start < lines.count {
            var end = start
            while end < lines.count, visible[end] == visible[start] { end += 1 }
            let part = Array(lines[start..<end])
            if visible[start] {
                blocks.append(.lines(part))
            } else {
                blocks.append(.fold(id: folds, lines: part))
                folds += 1
            }
            start = end
        }
        return blocks
    }
}

struct DiffScreen: View {
    let store: AppStore
    let ref: ProjectRef
    let path: String
    @State private var wraps = false
    /// How many lines of each fold are shown, from its top.
    @State private var shown: [Int: Int] = [:]

    private var file: ChangedFile? { store.project.changes.value?.files.first { $0.path == path } }
    private var subtitle: String {
        [ProjectPath.folder(path), file?.stat ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    var body: some View {
        Page(title: HiddenText.name(ProjectPath.name(path)), subtitle: subtitle.isEmpty ? ref.name : HiddenText.name(subtitle)) {
            if let file {
                if file.hidden {
                    Banner(icon: .keyhole, title: "Hidden by zptah", subtitle: "Keys, tokens and .env files are not shown on the phone.", style: .warning)
                } else if file.lines.isEmpty {
                    Banner(icon: .file, title: "No diff to show", subtitle: "Deleted, binary and large files have none.", style: .info)
                } else {
                    diff(file)
                }
            } else {
                Banner(icon: .success, title: "No longer changed", subtitle: "It has no uncommitted changes.", style: .success)
            }
        }
        .task {
            store.project.open(ref)
            if store.project.changes.value == nil { await store.loadChanges(ref) }
        }
    }

    @ViewBuilder private func diff(_ file: ChangedFile) -> some View {
        let content = VStack(spacing: 2) {
            ForEach(Array(DiffBlock.fold(file.lines).enumerated()), id: \.offset) { _, block in
                switch block {
                case .lines(let lines): rows(lines)
                case .fold(let id, let lines):
                    let open = min(shown[id] ?? 0, lines.count)
                    rows(Array(lines.prefix(open)))
                    if open < lines.count { foldRow(id, lines.count - open) }
                }
            }
        }
        Group {
            if wraps { content } else { ScrollView(.horizontal, showsIndicators: false) { content.frame(minWidth: 361) } }
        }
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        HStack(spacing: 14) {
            Icon(.list)
            Toggle(isOn: $wraps) { Text("Wrap lines").type(.row) }.toggleStyle(PillToggleStyle())
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 54)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .padding(.top, 14)
        Text("Deleted and binary files have no diff.").type(.meta, Tone.muted).padding(.top, 18)
    }

    private func rows(_ lines: [PatchLine]) -> some View {
        ForEach(Array(lines.enumerated()), id: \.offset) { PatchLineView(line: $0.element, wraps: wraps) }
    }

    private func foldRow(_ id: Int, _ hidden: Int) -> some View {
        Button { shown[id, default: 0] += 20 } label: {
            HStack(spacing: 14) {
                Text(hidden == 1 ? "1 unchanged line" : "\(hidden) unchanged lines").type(.meta, Tone.muted)
                Text("Show \(min(20, hidden)) more").type(.metaMedium, Tone.accent)
            }
            .frame(maxWidth: .infinity, minHeight: 32)
            .background(Tone.raised)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
    }
}
