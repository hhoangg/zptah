import SwiftUI

/// S92: what "Always allow" covers, before it is given.
struct AlwaysAllowSheet: View {
    let request: ApprovalRequest
    let onAlways: () -> Void
    let onOnce: () -> Void

    var body: some View {
        ConfirmSheet(
            icon: .shieldCheck, color: Tone.success, fill: Tone.successFill, top: 8,
            title: "Always allow this?", message: "\(request.asker) changes files in this project without asking, until this session ends."
        ) {
            FactGroupRaised(rows: [
                (.edit, "What", "Edit, add, move files"),
                (.folder, "Where", request.project ?? "This project"),
                (.clock, "Until", "This session ends"),
            ])
            .padding(.top, 16)
            VStack(alignment: .leading, spacing: 8) {
                PartLabel(text: "Not covered")
                RowGroup([0, 1], id: \.self, fill: Tone.raised) { index in
                    if index == 0 {
                        ListRow(icon: .card, title: "Payments", subtitle: "Only on the computer", iconColor: Tone.danger, trailing: .none)
                    } else {
                        ListRow(icon: .shieldAlert, title: "Other steps", subtitle: "Commands, websites, push, deploy", iconColor: Tone.warning, trailing: .none)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 16)
        } buttons: {
            Button("Always allow in this session", action: onAlways).buttonStyle(PillButtonStyle(height: 50))
            Button("Allow once", action: onOnce).buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        }
    }
}

private struct FactGroupRaised: View {
    let rows: [(IconName, String, String)]

    var body: some View {
        RowGroup(Array(rows.indices), id: \.self, fill: Tone.raised) { index in
            ListRow(icon: rows[index].0, title: rows[index].1, value: rows[index].2, trailing: .none)
        }
    }
}
