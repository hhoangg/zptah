import SwiftUI

/// The message box: one glass capsule that grows with the text and moves up with the keyboard. With files, or while
/// typing where the model is known, it opens into a card with the model and access under the words.
struct Composer: View {
    @Binding var text: String
    let placeholder: String
    let isWorking: Bool
    let canSend: Bool
    /// Why nothing can be sent now; replaces the box.
    let blocked: String?
    /// The wait is for a cloud instance: the box keeps its send button, off.
    var blockedByCloud = false
    var attachments: [ComposerAttachment] = []
    /// What the chat runs with; `nil` hides the two buttons.
    var model: String?
    var access: String?
    let onSend: () -> Void
    let onStop: () -> Void
    let onAttach: () -> Void
    /// `nil` hides the microphone.
    var onDictate: (() -> Void)?
    var onModel: () -> Void = {}
    var onRemove: (ComposerAttachment) -> Void = { _ in }
    var focus: FocusState<Bool>.Binding

    private var expanded: Bool { blocked == nil && (!attachments.isEmpty || focus.wrappedValue && model != nil) }

    var body: some View {
        Group {
            if let blocked {
                HStack(spacing: 10) {
                    Icon(blockedByCloud ? .wifiOff : .lock)
                    Text(blocked).type(blockedByCloud ? .body : .labelRegular, Tone.soft)
                    Spacer(minLength: 0)
                    if blockedByCloud {
                        Icon(.arrowUp, size: 18).frame(width: 36, height: 36).background(Tone.raised, in: Circle()).padding(.trailing, -8).accessibilityHidden(true)
                    }
                }
                .foregroundStyle(Tone.muted)
                .padding(.horizontal, 16)
                .frame(minHeight: 52)
                .accessibilityElement(children: .combine)
            } else {
                // One layout for both shapes, so the field keeps the keyboard when the box opens.
                VStack(alignment: .leading, spacing: 0) {
                    if !attachments.isEmpty { files }
                    HStack(alignment: .bottom, spacing: 0) {
                        if !expanded { sideButton(.add, "Add", width: 48, action: onAttach) }
                        field
                        if !expanded { trailing(micWidth: 48) }
                    }
                    .frame(minHeight: expanded ? 0 : 52)
                    if expanded { controls }
                }
            }
        }
        .glass(RoundedRectangle(cornerRadius: 26, style: .continuous), elevation: .bar)
        .padding(.horizontal, expanded ? 12 : Metric.margin)
    }

    private var field: some View {
        TextField("", text: $text, prompt: Text(placeholder).foregroundStyle(Tone.soft), axis: .vertical)
            .lineLimit(1...6)
            .focused(focus)
            .type(.body)
            .tint(Tone.accent)
            .padding(.top, expanded ? (attachments.isEmpty ? 14.5 : 12.5) : 14.5)
            .padding(.bottom, expanded ? 12.5 : 14.5)
            .padding(.leading, expanded ? 17 : 2)
            .padding(.trailing, expanded ? 17 : 0)
            .accessibilityLabel(placeholder)
    }

    private var files: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(attachments) { file in
                    HStack(spacing: 8) {
                        Icon(file.isImage ? .image : .file, size: 18).foregroundStyle(Tone.soft)
                        Text(file.name).type(.labelRegular).lineLimit(1).truncationMode(.middle).frame(maxWidth: 160).fixedSize()
                        Button { onRemove(file) } label: {
                            Icon(.close, size: 14).foregroundStyle(Tone.muted).frame(width: 24, height: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(PressableStyle())
                        .accessibilityLabel("Remove \(file.name)")
                    }
                    .padding(.leading, 10)
                    .padding(.trailing, 5)
                    .frame(height: 44)
                    .background(Tone.raised, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                }
            }
            .padding(.horizontal, 14)
        }
        .padding(.top, 14)
    }

    private var controls: some View {
        HStack(spacing: 6) {
            sideButton(.add, "Add", width: 36, height: 36, action: onAttach)
            if let model {
                Button(action: onModel) {
                    HStack(spacing: 4) {
                        Text(model).type(.metaMedium).lineLimit(1)
                        Icon(.chevronDown, size: 14).foregroundStyle(Tone.muted)
                    }
                    .padding(.leading, 12)
                    .padding(.trailing, 10)
                    .frame(height: 32)
                    .background(Tone.raised, in: Capsule())
                }
                .buttonStyle(PressableStyle())
                .layoutPriority(1)
                .accessibilityLabel("Model, \(model)")
            }
            if let access {
                Button(action: onModel) {
                    HStack(spacing: 4) {
                        Icon(.shield, size: 14)
                        Text(access).type(.metaMedium).lineLimit(1).fixedSize()
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 32)
                    .background(Tone.raised, in: Capsule())
                }
                .buttonStyle(PressableStyle())
                .accessibilityLabel("Access, \(access)")
            }
            trailing(micWidth: 36, height: 36)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .padding(.leading, 8)
        .padding(.trailing, 2)
        .padding(.bottom, 10)
    }

    private func trailing(micWidth: CGFloat, height: CGFloat = 52) -> some View {
        HStack(alignment: .bottom, spacing: 0) {
            if let onDictate { sideButton(.mic, "Dictate", width: micWidth, height: height, action: onDictate) }
            let stops = isWorking && !canSend
            Button(action: stops ? onStop : onSend) {
                Icon(stops ? .stop : .arrowUp, size: 20)
                    .foregroundStyle(stops || canSend ? Tone.inverse : Tone.muted)
                    .frame(width: 36, height: 36)
                    .background(stops || canSend ? Tone.inverseSurface : Tone.raised, in: Circle())
                    .frame(width: 48, height: height)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .disabled(!stops && !canSend)
            .accessibilityLabel(stops ? "Stop" : "Send")
            .padding(.trailing, 2)
        }
    }

    private func sideButton(_ icon: IconName, _ label: String, width: CGFloat, height: CGFloat = 52, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Icon(icon).foregroundStyle(Tone.soft).frame(width: width, height: height).contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel(label)
    }
}
