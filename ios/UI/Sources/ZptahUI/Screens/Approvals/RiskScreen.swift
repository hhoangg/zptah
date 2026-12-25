import SwiftUI

/// S98: what each level means and the most a phone may do with it. Opened from a risk label.
struct RiskScreen: View {
    private struct Level: Identifiable {
        let icon: IconName
        let color: Color
        let title: String
        let subtitle: String
        let most: String
        let style: StatusPill.Style
        var id: String { title }
    }

    private let levels = [
        Level(icon: .edit, color: Tone.success, title: "Low", subtitle: "Edit an ordinary project file", most: "Allow once", style: .success),
        Level(icon: .terminal, color: Tone.warning, title: "Medium", subtitle: "Common commands and build files", most: "Allow once", style: .warning),
        Level(icon: .shieldAlert, color: Tone.danger, title: "High", subtitle: "Anything else, secrets, CI, hooks", most: "Allow once", style: .danger),
        Level(icon: .card, color: Tone.danger, title: "Payment", subtitle: "Money or a saved password", most: "Deny only", style: .danger),
    ]

    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        Page(title: "Risk levels") {
            Text("zptah labels each request, so you know how closely to look.").type(.labelRegular, Tone.muted)
            RowGroup(levels) { level in
                HStack(spacing: 14) {
                    Icon(level.icon).foregroundStyle(level.color)
                    // Under the words at the largest sizes, or they break in the middle beside it.
                    let words = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6)) : AnyLayout(HStackLayout(spacing: 14))
                    words {
                        VStack(alignment: .leading, spacing: 1) {
                            Text(level.title).type(.row)
                            Text(level.subtitle).type(.meta, Tone.muted)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        StatusPill(text: level.most, style: level.style)
                    }
                }
                .padding(.leading, 16)
                .padding(.trailing, Metric.margin)
                .padding(.vertical, 10)
                .frame(minHeight: 66)
                .accessibilityElement(children: .combine)
            }
            .padding(.top, 14)
            Text("The label on the right is the most a phone can do. A step that mixes levels gets the higher one.").type(.meta, Tone.muted).padding(.top, 18)
            Text("Only a low-risk request can also be allowed from its notification.").type(.meta, Tone.muted).padding(.top, 12)
            Text("The level describes one request. Whether an answer can last, such as Allow in this conversation, is for the computer to offer.").type(.meta, Tone.muted).padding(.top, 12)
        }
    }
}
