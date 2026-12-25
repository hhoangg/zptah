import SwiftUI

/// What happened to an answer. The same banner on every approval surface.
struct AnswerStatusBanner: View {
    let state: AnswerState
    let computer: String

    var body: some View {
        switch state {
        case .new: Banner(icon: .timer, title: "New request", subtitle: "Buttons unlock in a moment.", style: .info)
        case .sent: Banner(icon: .spinner, title: "Answer sent", subtitle: "Waiting for \(computer).", style: .info)
        case .unconfirmed: Banner(icon: .warning, title: "Could not confirm the answer", subtitle: "It may have reached \(computer).", style: .warning)
        case .gone: Banner(icon: .success, title: "No longer waiting", subtitle: "Someone already answered it.", style: .success)
        case .linkLost: Banner(icon: .wifiOff, title: "The link was interrupted", subtitle: "Approvals unlock when it is back.", style: .danger)
        case .readOnly: Banner(icon: .keyhole, title: "This phone can only read", subtitle: "Approvals need Control.", style: .warning)
        case .needsDesktop: Banner(icon: .keyhole, title: "Allow it on the computer", subtitle: "\(computer) takes this Allow only there.", style: .warning)
        }
    }
}

/// Text with its hidden characters shown as marks.
public struct MarkedText: View {
    let segments: [HiddenText.Segment]
    public init(segments: [HiddenText.Segment]) { self.segments = segments }

    public var body: some View {
        Text(segments.reduce(into: AttributedString()) { text, segment in
            var part = AttributedString(segment.text)
            if segment.isMark { part.foregroundColor = Tone.warning }
            text += part
        })
    }

    var plain: String { HiddenText.plain(segments) }
}

/// A request's full text, wrapped so that nothing of it is off screen.
public struct RequestWell: View {
    let text: String
    let color: Color
    let fill: Color
    let padding: CGFloat

    public init(text: String, color: Color = Tone.soft, fill: Color = Tone.surface, padding: CGFloat = 14) {
        self.text = text
        self.color = color
        self.fill = fill
        self.padding = padding
    }

    public var body: some View {
        MarkedText(segments: HiddenText.inCodeOrder(HiddenText.segments(text)))
            .type(.code, color)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, padding)
            .padding(.vertical, 12)
            .background(fill, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
            .environment(\.layoutDirection, .leftToRight)
    }
}

/// Buttons stay off for a moment after a request appears, so a tap meant for the one before cannot decide it.
private struct Arming: ViewModifier {
    let id: String
    @State private var armed: String?

    func body(content: Content) -> some View {
        content
            .disabled(armed != id)
            .task(id: id) {
                try? await Task.sleep(for: .milliseconds(700))
                if !Task.isCancelled { armed = id }
            }
    }
}

extension View {
    func armed(for id: String) -> some View { modifier(Arming(id: id)) }
}

/// A page of a request that has none: still connecting, an error, or already answered.
struct NothingWaits: View {
    let chat: ChatStore
    let message: String

    var body: some View {
        if let error = chat.error {
            EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not load", message: error).padding(.top, 80)
        } else if chat.items.isEmpty {
            Spinner(size: 24).foregroundStyle(Tone.muted).frame(maxWidth: .infinity).padding(.top, 120).accessibilityLabel("Loading")
        } else {
            EmptyState(icon: .success, iconColor: Tone.success, title: "Nothing waits here", message: message).padding(.top, 80)
        }
    }
}

/// The buttons at the bottom of an approval page.
struct ActionFooter<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 10) { content }
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, Metric.margin)
            .padding(.top, 10)
            .background(Tone.background)
    }
}

/// An icon on a tinted disc, a title and a line: the head of a request's page.
struct RequestTitle: View {
    let icon: IconName
    let color: Color
    let fill: Color
    let title: [HiddenText.Segment]
    let subtitle: String

    var body: some View {
        HStack(spacing: 12) {
            Icon(icon, size: 24).foregroundStyle(color).frame(width: 48, height: 48).background(fill, in: Circle())
            VStack(alignment: .leading, spacing: 2) {
                MarkedText(segments: title).type(.title).fixedSize(horizontal: false, vertical: true)
                if !subtitle.isEmpty { Text(subtitle).type(.meta, Tone.muted) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// The small word above a part of a page, four points in from the margin.
struct PartLabel: View {
    let text: String
    var body: some View {
        Text(text).type(.metaMedium, Tone.muted).padding(.horizontal, 4).accessibilityAddTraits(.isHeader)
    }
}

/// Rows of what else is known: "Site — docs.example".
struct FactGroup: View {
    let facts: [ApprovalRequest.Fact]
    var open: (ApprovalRequest.Fact) -> Void = { _ in }

    var body: some View {
        RowGroup(facts, id: \.self) { fact in
            let row = ListRow(
                icon: IconName(rawValue: fact.icon) ?? .info, title: fact.title, value: fact.value.isEmpty ? nil : fact.value,
                valueColor: fact.icon == IconName.warning.rawValue ? Tone.warning : Tone.muted,
                iconColor: fact.icon == IconName.warning.rawValue ? Tone.warning : Tone.text,
                trailing: fact.opens ? .chevron : .none
            )
            if fact.opens {
                Button { open(fact) } label: { row }.buttonStyle(RowButtonStyle())
            } else {
                row
            }
        }
    }
}

extension ApprovalRequest.Risk {
    var label: String {
        switch self {
        case .low: "Low risk"
        case .medium: "Medium risk"
        case .high: "High risk"
        case .payment: "Payment"
        }
    }

    var pill: StatusPill.Style {
        switch self {
        case .low: .success
        case .medium: .warning
        case .high, .payment: .danger
        }
    }
}
