import SwiftUI

/// Something an agent wants to do. The buttons come from `ApprovalPolicy`, never from the card itself.
struct ApprovalCard: View {
    let request: ApprovalRequest
    let now: Date
    let answers: [ApprovalPolicy.Answer]
    let canControl: Bool
    let onAnswer: (ApprovalPolicy.Answer) -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            header
            if !request.summary.isEmpty { Text(request.summary).type(.labelRegular, Tone.soft).fixedSize(horizontal: false, vertical: true) }
            if !request.detail.isEmpty {
                Text(request.detail)
                    .type(.code)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
                    .background(Tone.background, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
            }
            if let note = ApprovalPolicy.note(for: request, canControl: canControl) {
                HStack(spacing: 6) {
                    Icon(.lock, size: 16)
                    Text(note).type(.meta, Tone.muted)
                }
                .foregroundStyle(Tone.muted)
                .accessibilityElement(children: .combine)
            }
            buttons
        }
        .padding(17)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Approval: \(request.title)")
    }

    private var header: some View {
        let stacked = typeSize.isAccessibilitySize
        let layout = stacked ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 10))
        return layout {
            HStack(spacing: 10) {
                Icon(icon, size: 20)
                    .foregroundStyle(color)
                    .frame(width: 40, height: 40)
                    .background(fill, in: Circle())
                VStack(alignment: .leading, spacing: 0) {
                    Text(request.title).type(.headline).lineLimit(stacked ? 3 : 1)
                    Text(meta).type(.caption, Tone.muted).lineLimit(stacked ? 3 : 1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let label { StatusPill(text: label, style: pillStyle) }
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private var buttons: some View {
        if request.kind == .payment, answers.contains(.deny) {
            Button("Deny payment") { onAnswer(.deny) }.buttonStyle(PillButtonStyle(variant: .destructive))
        } else {
            let pair = answers.filter { $0 != .allowForSession }
            if !pair.isEmpty {
                let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 9)) : AnyLayout(HStackLayout(spacing: 9))
                layout {
                    Button("Deny") { onAnswer(.deny) }.buttonStyle(PillButtonStyle(variant: .secondary))
                    if pair.contains(.allowOnce) {
                        Button("Allow once") { onAnswer(.allowOnce) }.buttonStyle(PillButtonStyle(variant: .primary))
                    }
                }
            }
            if answers.contains(.allowForSession) {
                Button { onAnswer(.allowForSession) } label: {
                    Text("Always allow in this session")
                        .type(.label, Tone.accent)
                        .frame(maxWidth: .infinity, minHeight: 36)
                        .touchTarget(height: 36)
                }
                .buttonStyle(PressableStyle())
            }
        }
    }

    private var meta: String {
        [request.asker, request.at.map { Format.ago($0, now: now) }].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private var icon: IconName {
        switch request.kind {
        case .payment: .card
        case .savedPassword: .key
        case _ where request.risk == .high: .shieldAlert
        case .editFiles: .edit
        case .command: .terminal
        case .unknown: .shield
        }
    }

    private var label: String? {
        if request.kind == .payment { return "Payment" }
        if request.kind == .savedPassword { return "Password" }
        switch request.risk {
        case .low: return "Low risk"
        case .medium: return "Medium risk"
        case .high: return "High risk"
        case nil: return nil
        }
    }

    private var pillStyle: StatusPill.Style {
        if request.kind == .payment || request.kind == .savedPassword { return .danger }
        switch request.risk {
        case .low: return .success
        case .medium: return .warning
        case .high: return .danger
        case nil: return .neutral
        }
    }

    private var color: Color {
        switch pillStyle {
        case .success: Tone.success
        case .warning: Tone.warning
        case .danger: Tone.danger
        default: Tone.text
        }
    }

    private var fill: Color {
        switch pillStyle {
        case .success: Tone.successFill
        case .warning: Tone.warningFill
        case .danger: Tone.dangerFill
        default: Tone.raised
        }
    }
}
