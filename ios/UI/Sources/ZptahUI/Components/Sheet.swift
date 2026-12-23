import SwiftUI

/// The chrome of every sheet: handle, title, and a word on each side.
struct SheetScaffold<Content: View>: View {
    let title: String
    var done = "Done"
    let onDone: () -> Void
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            content.padding(.horizontal, Metric.margin).padding(.bottom, 24)
        }
        .scrollBounceBehavior(.basedOnSize)
        .safeAreaInset(edge: .top, spacing: 0) {
            ZStack {
                Text(title).type(.headline).accessibilityAddTraits(.isHeader)
                HStack {
                    Spacer()
                    Button(action: onDone) { Text(done).type(.label, Tone.accent).touchTarget(height: 20) }.buttonStyle(PressableStyle())
                }
            }
            .padding(.horizontal, Metric.margin)
            .padding(.top, 28)
            .padding(.bottom, 14)
            .background(Tone.sheet)
        }
        .background(Tone.sheet)
        .presentationBackground(Tone.sheet)
        .presentationCornerRadius(Metric.sheetRadius)
        .presentationDragIndicator(.visible)
        .preferredColorScheme(.dark)
    }
}
