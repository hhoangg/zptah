import SwiftUI

/// A coloured notice above the content, with an optional action word on the right.
struct Banner: View {
    enum Style { case info, success, warning, danger }

    let icon: IconName
    let title: String
    let subtitle: String
    let style: Style
    var action: String?
    /// Makes `action` a button: only it acts, not the rest of the banner.
    var run: (() -> Void)?
    /// In place of the style's colour.
    var iconColor: Color?

    var body: some View {
        HStack(spacing: 12) {
            Icon(icon).foregroundStyle(iconColor ?? color)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).type(.label)
                Text(subtitle).type(.meta, Tone.soft)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let action {
                if let run {
                    Button(action: run) { Text(action).type(.label, color).frame(minWidth: 44, minHeight: 44, alignment: .trailing).contentShape(Rectangle()) }
                        .buttonStyle(.plain)
                } else {
                    Text(action).type(.label, color)
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 62)
        .background(fill, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
        .contentShape(Rectangle())
        .accessibilityElement(children: run == nil ? .combine : .contain)
    }

    private var color: Color {
        switch style {
        case .info: Tone.accent
        case .success: Tone.success
        case .warning: Tone.warning
        case .danger: Tone.danger
        }
    }

    private var fill: Color {
        switch style {
        case .info: Tone.accentFill
        case .success: Tone.successFill
        case .warning: Tone.warningFill
        case .danger: Tone.dangerFill
        }
    }
}

/// Nothing to show, and what to do about it.
struct EmptyState: View {
    let icon: IconName
    var iconColor: Color = Tone.text
    let title: String
    let message: String
    /// Between the title and the message, and the widest the message gets.
    var spacing: CGFloat = 8
    var width: CGFloat = 300

    var body: some View {
        VStack(spacing: 0) {
            Icon(icon, size: 34)
                .foregroundStyle(iconColor)
                .frame(width: 76, height: 76)
                .background(Tone.surface, in: Circle())
                .padding(.bottom, 24)
            Text(title).type(.title).accessibilityAddTraits(.isHeader)
            Text(message).type(.body, Tone.muted).frame(maxWidth: width).padding(.top, spacing)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
    }
}

/// A short result that goes away by itself. VoiceOver reads it when it appears.
struct Toast: View {
    let text: String
    var done = false
    /// In place of the check.
    var icon: IconName?

    var body: some View {
        HStack(spacing: 8) {
            if let icon {
                Icon(icon, size: 18).foregroundStyle(icon == .timer ? Tone.accent : Tone.muted)
            } else if done {
                Icon(.success, size: 18).foregroundStyle(Tone.success)
            }
            Text(text)
        }
            .type(.label)
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
            .background(Tone.raised, in: Capsule())
            .overlay(Capsule().strokeBorder(Tone.rail, lineWidth: 1))
    }
}

private struct ToastModifier: ViewModifier {
    @Binding var text: String?
    let bottom: CGFloat
    var succeeded: String?
    var mark: (text: String, icon: IconName)?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content.overlay(alignment: .bottom) {
            if let text {
                Toast(text: text, done: text == succeeded, icon: mark?.text == text ? mark?.icon : nil)
                    .padding(.horizontal, Metric.margin)
                    .padding(.bottom, bottom)
                    .transition(reduceMotion ? .opacity : .move(edge: .bottom).combined(with: .opacity))
                    .task(id: text) {
                        AccessibilityNotification.Announcement(text).post()
                        try? await Task.sleep(for: .seconds(3))
                        if !Task.isCancelled { self.text = nil }
                    }
            }
        }
        .animation(.easeOut(duration: 0.2), value: text)
    }
}

extension View {
    func toast(_ text: Binding<String?>, bottom: CGFloat, succeeded: String? = nil, mark: (text: String, icon: IconName)? = nil) -> some View {
        modifier(ToastModifier(text: text, bottom: bottom, succeeded: succeeded, mark: mark))
    }
}
