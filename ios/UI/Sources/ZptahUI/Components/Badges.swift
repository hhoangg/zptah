import SwiftUI

/// A small coloured label: "Needs you", "Low risk", "Payment".
struct StatusPill: View {
    enum Style { case neutral, info, success, warning, danger }

    let text: String
    let style: Style

    var body: some View {
        Text(text)
            .type(.caption, foreground)
            .lineLimit(1)
            .padding(.horizontal, 9)
            .padding(.vertical, 4)
            .background(background, in: Capsule())
            .fixedSize()
    }

    private var foreground: Color {
        switch style {
        case .neutral: Tone.soft
        case .info: Tone.accent
        case .success: Tone.success
        case .warning: Tone.warning
        case .danger: Tone.danger
        }
    }

    private var background: Color {
        switch style {
        case .neutral: Tone.raised
        case .info: Tone.accentFill
        case .success: Tone.successFill
        case .warning: Tone.warningFill
        case .danger: Tone.dangerFill
        }
    }
}

/// A filter above a list. With `opensList` it has a chevron and opens a sheet.
struct FilterChip: View {
    let label: String
    let isSelected: Bool
    var opensList = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text(label).type(.label).lineLimit(1)
                if opensList { Icon(.chevronDown, size: 14).foregroundStyle(Tone.text) }
            }
            .padding(.horizontal, 14)
            .frame(minHeight: 36)
            .background(isSelected ? Tone.rail : Tone.surface, in: Capsule())
            .overlay { if isSelected { Capsule().strokeBorder(Tone.muted, lineWidth: 1) } }
            .touchTarget(height: 36)
        }
        .buttonStyle(PressableStyle())
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

/// The chips scroll sideways when they do not fit (large text, long project names).
struct ChipRow<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) { content }.padding(.horizontal, Metric.margin)
        }
        .scrollClipDisabled()
        .padding(.horizontal, -Metric.margin)
    }
}
