import SwiftUI

/// The search box above a list: accent edge while typing, and a button that empties it.
struct SearchField: View {
    let placeholder: String
    @Binding var text: String
    var focus: FocusState<Bool>.Binding

    var body: some View {
        HStack(spacing: 4) {
            Icon(.search, size: 20).foregroundStyle(Tone.muted).padding(.trailing, 6)
            TextField("", text: $text, prompt: Text(placeholder).foregroundStyle(Tone.muted))
                .type(.body)
                .focused(focus)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .accessibilityLabel(placeholder)
            if !text.isEmpty {
                Button { text = "" } label: { Icon(.cancelCircle, size: 20).foregroundStyle(Tone.muted).touchTarget(height: 20) }
                    .buttonStyle(PressableStyle())
                    .accessibilityLabel("Clear")
            }
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 44)
        .background(Tone.surface, in: Capsule())
        .overlay(Capsule().strokeBorder(focus.wrappedValue ? Tone.accent : .clear, lineWidth: 1))
        .contentShape(Capsule())
        .onTapGesture { focus.wrappedValue = true }
    }
}
