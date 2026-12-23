import SwiftUI

/// The message box: one glass capsule that grows with the text and moves up with the keyboard.
struct Composer: View {
    @Binding var text: String
    let placeholder: String
    let isWorking: Bool
    let canSend: Bool
    /// Why nothing can be sent now; replaces the box.
    let blocked: String?
    let onSend: () -> Void
    let onStop: () -> Void
    let onAttach: () -> Void
    let onDictate: () -> Void
    var focus: FocusState<Bool>.Binding

    var body: some View {
        Group {
            if let blocked {
                HStack(spacing: 10) {
                    Icon(.lock)
                    Text(blocked).type(.labelRegular, Tone.soft)
                    Spacer(minLength: 0)
                }
                .foregroundStyle(Tone.muted)
                .padding(.horizontal, 16)
                .frame(minHeight: 52)
                .accessibilityElement(children: .combine)
            } else {
                field
            }
        }
        .glass(RoundedRectangle(cornerRadius: 26, style: .continuous), elevation: .bar)
        .padding(.horizontal, Metric.margin)
    }

    private var field: some View {
        HStack(alignment: .bottom, spacing: 0) {
            sideButton(.add, "Attach a file", action: onAttach)
            TextField("", text: $text, prompt: Text(placeholder).foregroundStyle(Tone.soft), axis: .vertical)
                .lineLimit(1...6)
                .focused(focus)
                .type(.body)
                .tint(Tone.accent)
                .padding(.vertical, 14.5)
                .padding(.leading, 2)
                .accessibilityLabel(placeholder)
            sideButton(.mic, "Dictate", action: onDictate)
            let stops = isWorking && !canSend
            Button(action: stops ? onStop : onSend) {
                Icon(stops ? .stop : .arrowUp, size: 20)
                    .foregroundStyle(stops || canSend ? Tone.inverse : Tone.muted)
                    .frame(width: 36, height: 36)
                    .background(stops || canSend ? Tone.inverseSurface : Tone.raised, in: Circle())
                    .frame(width: 48, height: 52)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .disabled(!stops && !canSend)
            .accessibilityLabel(stops ? "Stop" : "Send")
            .padding(.trailing, 2)
        }
        .frame(minHeight: 52)
    }

    private func sideButton(_ icon: IconName, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Icon(icon).foregroundStyle(Tone.soft).frame(width: 48, height: 52).contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel(label)
    }
}
