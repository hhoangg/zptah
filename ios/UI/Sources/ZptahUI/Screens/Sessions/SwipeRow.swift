import SwiftUI

/// A row that slides aside for Archive and Delete (S192). One row is open at a time.
struct SwipeRow<Content: View>: View {
    let id: String
    @Binding var open: String?
    let enabled: Bool
    let onArchive: () -> Void
    /// `nil` when the computer would refuse it: a cloud session is deleted there only.
    let onDelete: (() -> Void)?
    @ViewBuilder let content: Content
    @GestureState private var drag: CGFloat = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var reveal: CGFloat { onDelete == nil ? 84 : 168 }

    var body: some View {
        let offset = min(0, max(-reveal, (open == id ? -reveal : 0) + drag))
        content
            .offset(x: offset)
            .background(alignment: .trailing) {
                if offset < 0 {
                    HStack(spacing: 0) {
                        action(.archive, "Archive", Tone.text, Tone.raised, onArchive)
                        if let onDelete { action(.trash, "Delete", Tone.danger, Tone.dangerFill, onDelete) }
                    }
                }
            }
            .clipped()
            .gesture(
                DragGesture(minimumDistance: 20)
                    .updating($drag) { value, state, _ in
                        if abs(value.translation.width) > abs(value.translation.height) { state = value.translation.width }
                    }
                    .onEnded { value in
                        guard abs(value.translation.width) > abs(value.translation.height) else { return }
                        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) {
                            open = value.translation.width < -60 ? id : open == id && value.translation.width < 40 ? id : nil
                        }
                    },
                including: enabled ? .all : .subviews
            )
            .accessibilityActions {
                if enabled {
                    Button("Archive", action: onArchive)
                    if let onDelete { Button("Delete", action: onDelete) }
                }
            }
    }

    private func action(_ icon: IconName, _ title: String, _ color: Color, _ fill: Color, _ run: @escaping () -> Void) -> some View {
        Button {
            open = nil
            run()
        } label: {
            VStack(spacing: 4) {
                Icon(icon, size: 20)
                Text(title).type(.caption, color)
            }
            .foregroundStyle(color)
            .frame(width: 84)
            .frame(maxHeight: .infinity)
            .background(fill)
        }
        .buttonStyle(PressableStyle())
    }
}
