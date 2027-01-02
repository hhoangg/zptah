import SwiftUI

/// S27: the reactions and actions that open under a message. Reactions stay on this phone.
struct MessageActions: View {
    let text: String
    let reaction: String?
    let isMono: Bool
    let onReact: (String) -> Void
    let onReply: () -> Void
    let onCopy: () -> Void
    let onUnread: () -> Void

    static let reactions = ["👍", "❤️", "🎉", "👀", "🙏", "🔥", "😂"]

    /// The design draws the heart as a plain glyph, not as the red emoji.
    static func glyph(_ reaction: String) -> String { reaction == "❤️" ? "\u{2665}\u{FE0E}" : reaction }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 0) {
                ForEach(Self.reactions, id: \.self) { emoji in
                    Button { onReact(emoji) } label: {
                        Text(Self.glyph(emoji)).font(.system(size: 22)).foregroundStyle(Tone.text)
                            .frame(maxWidth: .infinity, minHeight: 44)
                            .background(emoji == reaction ? Tone.rail : .clear, in: Circle())
                    }
                    .buttonStyle(PressableStyle())
                    .accessibilityLabel("React \(emoji)")
                    .accessibilityAddTraits(emoji == reaction ? .isSelected : [])
                }
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 6)
            .background(Tone.raised, in: Capsule())
            VStack(spacing: 0) {
                action(.reply, "Reply", onReply)
                divider
                action(.copy, "Copy", onCopy)
                if isMono {
                    divider
                    action(.chat, "Mark unread", onUnread)
                }
            }
            .background(Tone.raised)
            .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            Text(isMono ? "Reactions stay on this phone. They are not sent to the Mono." : "Reactions stay on this phone.")
                .type(.meta, Tone.muted)
                .padding(.top, 6)
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    private var divider: some View { Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset) }

    private func action(_ icon: IconName, _ title: String, _ run: @escaping () -> Void) -> some View {
        Button(action: run) { ListRow(icon: icon, title: title, trailing: .none) }.buttonStyle(RowButtonStyle())
    }
}

/// S62: the steps of the turn that runs, on a rail.
struct StepList: View {
    let steps: [WorkStepRow]

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(steps.enumerated()), id: \.element.id) { index, step in
                HStack(spacing: 12) {
                    VStack(spacing: 2) {
                        rail
                        Icon(icon(step.kind), size: 16).foregroundStyle(step.failed ? Tone.danger : Tone.muted)
                        rail
                    }
                    .frame(width: 18)
                    Text(step.label).type(.labelRegular, Tone.soft).lineLimit(1).truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if let note = step.note { Text(note).type(.codeSmall, Tone.muted) }
                }
                .frame(minHeight: 40)
                .accessibilityElement(children: .combine)
                .accessibilityValue(step.failed ? "Failed" : "")
            }
        }
        .padding(.leading, 0)
    }

    private var rail: some View { Rectangle().fill(Tone.rail).frame(width: 1).frame(maxHeight: .infinity) }

    private func icon(_ kind: WorkStepRow.Kind) -> IconName {
        switch kind {
        case .read: .file
        case .edit: .edit
        case .run: .terminal
        case .agent: .bot
        case .search: .search
        case .other: .circle
        }
    }
}

/// S38: a message one Mono sent another.
struct MonoNoteCard: View {
    let note: MonoNote

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                PixelMono(note.fromLook, size: 20)
                Text(note.from).type(.metaMedium)
                Icon(.chevronRight, size: 14).foregroundStyle(Tone.muted)
                PixelMono(note.toLook, size: 20)
                Text(note.to).type(.metaMedium)
                Text(note.time).type(.caption, Tone.muted)
            }
            .frame(minHeight: 24)
            Text(note.text).type(.labelRegular, Tone.soft)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(EdgeInsets(top: 12, leading: 14, bottom: 14, trailing: 14))
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(note.from) to \(note.to), \(note.time): \(note.text)")
    }
}

/// S161: why the agent stopped, and what can be done about it from here.
struct FailureCard: View {
    let failure: Failure
    let onDetails: () -> Void
    let onSwitchAccount: (() -> Void)?
    let onRetry: (() -> Void)?

    var body: some View {
        VStack(spacing: 12) {
            if failure.accountGone {
                Banner(icon: .lock, title: failure.title, subtitle: failure.message, style: .danger)
            } else {
                Button(action: onDetails) { Banner(icon: .warning, title: failure.title, subtitle: failure.message, style: .danger, action: "Details") }
                    .buttonStyle(PressableStyle())
            }
            if rows.count > 0 {
                RowGroup(rows, id: \.self) { row in
                    Button { row == "account" ? onSwitchAccount?() : onRetry?() } label: {
                        if row == "account" {
                            ListRow(icon: .account, title: "Switch account", subtitle: "Opens a new chat")
                        } else {
                            ListRow(icon: .refresh, title: "Try again", trailing: .none)
                        }
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
        }
    }

    private var rows: [String] {
        [failure.accountGone && onSwitchAccount != nil ? "account" : nil, failure.canRetry && onRetry != nil ? "retry" : nil].compactMap { $0 }
    }
}

/// A long message of the user, four lines until "Show more".
struct UserBubble: View {
    let text: String
    @State private var expanded = false

    static func isLong(_ text: String) -> Bool { text.count > 140 || text.split(separator: "\n").count > 4 }
    private var long: Bool { Self.isLong(text) }

    var body: some View {
        VStack(alignment: .trailing, spacing: 6) {
            Text(text)
                .type(.body)
                .lineLimit(long && !expanded ? 4 : nil)
                .textSelection(.enabled)
                .padding(.horizontal, 16)
                .padding(.vertical, 9.5)
                .background(Tone.bubble, in: RoundedRectangle(cornerRadius: 21, style: .continuous))
                .accessibilityLabel("You: \(text)")
            if long {
                Button(expanded ? "Show less" : "Show more") { expanded.toggle() }
                    .buttonStyle(PressableStyle())
                    .type(.metaMedium, Tone.accent)
                    .touchTarget(height: 18)
            }
        }
        .padding(.leading, 48)
        .frame(maxWidth: .infinity, alignment: .trailing)
    }
}
