import SwiftUI

/// S39: a Mono nobody wrote to yet.
struct NewMonoChat: View {
    let mono: MonoSummary
    /// Puts a suggestion in the message box; nothing is sent until the user does.
    let ask: (String) -> Void

    private static let suggestions: [(IconName, String)] = [
        (.sparkle, "What can you do for this project?"), (.pr, "Watch my pull requests"), (.calendar, "Send me a summary every morning"),
    ]

    var body: some View {
        VStack(spacing: 0) {
            PixelMono(mono.look, size: 88).padding(.top, 83)
            Text("Say hello to \(mono.name)").type(.title).multilineTextAlignment(.center).padding(.top, 24).accessibilityAddTraits(.isHeader)
            Text("\(mono.name) works in the background and replies here.").type(.body, Tone.muted)
                .multilineTextAlignment(.center).frame(maxWidth: 260).padding(.top, 8)
            VStack(alignment: .leading, spacing: 0) {
                SectionLabel(title: "Try asking")
                RowGroup(Self.suggestions, id: \.1) { icon, text in
                    Button { ask(text) } label: { ListRow(icon: icon, title: text, trailing: .none) }.buttonStyle(RowButtonStyle())
                }
            }
            .padding(.top, 30)
        }
        .frame(maxWidth: .infinity)
    }
}
