import SwiftUI

/// S98: what each level means and the most a phone may do with it. Opened from a risk label, so the real app shows it
/// only once a computer sends levels.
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
        Level(icon: .edit, color: Tone.success, title: "Low", subtitle: "Edit files in the project", most: "Always allow", style: .success),
        Level(icon: .terminal, color: Tone.warning, title: "Medium", subtitle: "Run or install", most: "Allow once", style: .warning),
        Level(icon: .shieldAlert, color: Tone.danger, title: "High", subtitle: "Push, deploy, delete", most: "Allow once", style: .danger),
        Level(icon: .card, color: Tone.danger, title: "Payment", subtitle: "Money or a saved password", most: "Deny only", style: .danger),
    ]

    var body: some View {
        Page(title: "Risk levels") {
            Text("zptah labels each request, so you know how closely to look.").type(.labelRegular, Tone.muted)
            RowGroup(levels) { level in
                HStack(spacing: 14) {
                    Icon(level.icon).foregroundStyle(level.color)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(level.title).type(.row)
                        Text(level.subtitle).type(.meta, Tone.muted)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    StatusPill(text: level.most, style: level.style)
                }
                .padding(.leading, 16)
                .padding(.trailing, Metric.margin)
                .padding(.vertical, 10)
                .frame(minHeight: 66)
                .accessibilityElement(children: .combine)
            }
            .padding(.top, 14)
            Text("The label on the right is the most a phone can do. A step that mixes levels gets the higher one.").type(.meta, Tone.muted).padding(.top, 18)
            PartLabel(text: "How long Always allow lasts").padding(.top, 12)
            RowGroup([0, 1], id: \.self) { index in
                if index == 0 {
                    ListRow(icon: .edit, title: "File edits", subtitle: "Until the session ends", trailing: .none)
                } else {
                    ListRow(icon: .globe, title: "Websites and commands", subtitle: "Saved for the project, only on the computer", trailing: .none)
                }
            }
            .padding(.top, 8)
        }
    }
}
