import SwiftUI

/// S58: a plan waiting for a go. No computer sends one, so only the sample app can show this.
struct PlanScreen: View {
    let store: AppStore

    var body: some View {
        if let plan = store.plan {
            Page(title: "Plan", subtitle: plan.chat.title, content: {
                Text(plan.title).type(.title).accessibilityAddTraits(.isHeader)
                Text(plan.intro).type(.labelRegular, Tone.muted).fixedSize(horizontal: false, vertical: true).padding(.top, 8)
                RowGroup(plan.steps) { step in
                    HStack(spacing: 14) {
                        Icon(.circle).foregroundStyle(Tone.muted)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(step.title).type(.row, Tone.muted).lineLimit(2)
                            Text(step.place).type(.caption, Tone.muted).lineLimit(1)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Text(step.files).type(.meta, Tone.muted)
                    }
                    .padding(.leading, 16)
                    .padding(.trailing, Metric.margin)
                    .padding(.vertical, 6)
                    .frame(minHeight: 52)
                    .accessibilityElement(children: .combine)
                }
                .padding(.top, 14)
                PartLabel(text: "Risks").padding(.top, 18)
                Text(plan.risks).type(.labelRegular, Tone.soft).fixedSize(horizontal: false, vertical: true).padding(.top, 8)
                RowGroup([0, 1], id: \.self) { index in
                    Button { store.path.append(.upcoming(index == 0 ? "Files of the plan" : "Access")) } label: {
                        ListRow(icon: index == 0 ? .note : .shield, title: index == 0 ? "Files it will touch" : "Access while it runs", value: index == 0 ? "\(plan.fileCount)" : plan.access)
                    }
                    .buttonStyle(RowButtonStyle())
                }
                .padding(.top, 16)
            }, footer: {
                ActionFooter {
                    Button("Start with this plan") { store.toast = "Sample data: nothing runs" }.buttonStyle(PillButtonStyle(height: 50))
                    Button("Ask for changes") { store.open(plan.chat) }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                }
            })
        } else {
            UpcomingScreen(title: "Plan")
        }
    }
}
