import SwiftUI

/// The pill buttons: full width in a card or a sheet, or as wide as their text.
struct PillButtonStyle: ButtonStyle {
    enum Variant { case primary, secondary, destructive, warning, ghost }

    var variant: Variant = .primary
    var height: CGFloat = 46
    var fillsWidth = true
    /// At the sides of the words: less for two buttons side by side.
    var padding: CGFloat = 18

    func makeBody(configuration: Configuration) -> some View {
        PillButtonBody(style: self, configuration: configuration)
    }

    private struct PillButtonBody: View {
        let style: PillButtonStyle
        let configuration: Configuration
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            configuration.label
                .type(.button, foreground)
                .multilineTextAlignment(.center)
                .padding(.horizontal, style.padding)
                .padding(.vertical, 6)
                .frame(maxWidth: style.fillsWidth ? .infinity : nil, minHeight: style.height)
                .background(background, in: Capsule())
                .contentShape(Capsule())
                // Dimmed as one picture, so the words do not fade into their own button.
                .compositingGroup()
                .opacity(isEnabled ? (configuration.isPressed ? 0.7 : 1) : 0.4)
        }

        private var foreground: Color {
            switch style.variant {
            case .primary: Tone.inverse
            case .secondary: Tone.text
            case .destructive: Tone.danger
            case .warning: Tone.warning
            case .ghost: Tone.accent
            }
        }

        private var background: Color {
            switch style.variant {
            case .primary: Tone.inverseSurface
            case .secondary: Tone.raised
            case .destructive: Tone.dangerFill
            case .warning: Tone.warningFill
            case .ghost: .clear
            }
        }
    }
}

/// Fades a pressed row or link; nothing else moves.
struct PressableStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.opacity(configuration.isPressed ? 0.6 : 1)
    }
}

/// A row in a group: the pressed row lights up edge to edge.
struct RowButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(Rectangle())
            .background(configuration.isPressed ? Color.white.opacity(0.05) : .clear)
    }
}

/// A round 44 pt button on glass: search, compose, back, info, jump to latest.
struct GlassIconButton: View {
    let icon: IconName
    let label: String
    var iconSize: CGFloat = 22
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Icon(icon, size: iconSize)
                .foregroundStyle(Tone.text)
                .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                .frame(width: Metric.touch, height: Metric.touch)
                .contentShape(Circle())
        }
        .buttonStyle(GlassButtonStyle(shape: Circle()))
        .accessibilityLabel(label)
        .accessibilityShowsLargeContentViewer { Text(label) }
    }
}

struct GlassButtonStyle<S: InsettableShape>: ButtonStyle {
    let shape: S
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(configuration.isPressed ? Tone.glassPressed : .clear, in: shape)
            .glass(shape, elevation: .button)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
    }
}
