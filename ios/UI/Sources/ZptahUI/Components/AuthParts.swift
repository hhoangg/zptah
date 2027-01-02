import SwiftUI

/// A page of sign-in, recovery or pairing: there is no computer yet, so it takes values and actions, not the store.
/// The buttons sit at the bottom, `lift` points above the safe area.
struct AuthPage<Content: View, Buttons: View>: View {
    var title: String?
    var subtitle: String?
    var back: (() -> Void)?
    var lift: CGFloat = 0
    @ViewBuilder let content: Content
    @ViewBuilder let buttons: Buttons

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) { content }
                .frame(maxWidth: 640, alignment: .leading)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, Metric.margin)
                .padding(.top, title == nil ? 0 : 8)
                .padding(.bottom, 16)
        }
        .scrollBounceBehavior(.basedOnSize)
        .scrollDismissesKeyboard(.interactively)
        .safeAreaInset(edge: .top, spacing: 0) {
            if let title { PageHeader(title: title, subtitle: subtitle, back: back) }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(spacing: 10) { buttons }
                .frame(maxWidth: 640)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, Metric.margin)
                .padding(.bottom, lift)
                .background(Tone.background)
        }
        .background(Tone.background.ignoresSafeArea())
        .preferredColorScheme(.dark)
        .tint(Tone.accent)
        .toolbar(.hidden, for: .navigationBar)
    }
}

/// The wide button of these pages.
struct WideButton: View {
    let label: String
    var icon: IconName?
    var variant: PillButtonStyle.Variant = .primary
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                if let icon { Icon(icon, size: 18) }
                Text(label)
            }
        }
        .buttonStyle(PillButtonStyle(variant: variant, height: variant == .ghost ? 46 : 50))
        .disabled(disabled)
    }
}

/// A round mark, a title and a few lines: the middle of a step.
struct Hero: View {
    let icon: IconName
    let color: Color
    let fill: Color
    let title: String
    let message: String
    var size: CGFloat = 88

    var body: some View {
        VStack(spacing: 0) {
            Icon(icon, size: size > 80 ? 38 : 35).foregroundStyle(color)
                .frame(width: size, height: size)
                .background(fill, in: Circle())
                .accessibilityHidden(true)
            Text(title).type(.title).padding(.top, 16).accessibilityAddTraits(.isHeader)
            Text(message).type(.body, Tone.muted).padding(.top, 10)
        }
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
    }
}

/// A named text box with a hint, or what is wrong with it, under it.
struct LabeledField: View {
    /// What an empty box says; `nil` repeats the label.
    var placeholder: String?
    let label: String
    @Binding var text: String
    var hint: String?
    var error: String?
    /// For codes and handles: no correction, no capitals.
    var verbatim = false
    var code = false
    /// Grows with what is typed, for a longer text.
    var multiline = false
    /// Takes the keyboard when it appears.
    var autofocus = false
    @FocusState private var typing: Bool
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(label).type(.metaMedium, Tone.soft)
            TextField(placeholder ?? label, text: $text, axis: multiline ? .vertical : .horizontal)
                .lineLimit(multiline ? 1...5 : 1...1)
                .type(.body, isEnabled ? Tone.text : Tone.muted)
                .accessibilityLabel(label)
                .textInputAutocapitalization(verbatim ? .never : .words)
                .autocorrectionDisabled(verbatim)
                .textContentType(code ? .oneTimeCode : nil)
                .focused($typing)
                .task {
                    guard autofocus else { return }
                    try? await Task.sleep(for: .milliseconds(450))
                    typing = true
                }
                .padding(.horizontal, 16)
                .padding(.vertical, multiline ? 6 : 0)
                .frame(minHeight: 50)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous)
                    .strokeBorder(error != nil ? Tone.danger : typing ? Tone.accent : Tone.border, lineWidth: 1))
            if let error {
                Text(error).type(.meta, Tone.danger)
            } else if let hint {
                Text(hint).type(.meta, Tone.muted)
            }
        }
    }
}
