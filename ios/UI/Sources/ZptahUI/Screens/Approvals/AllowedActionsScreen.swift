import SwiftUI

/// S94, S96 and S97: what runs without asking, with a way to take it back (S95). Reached only with an
/// `AllowListBackend`.
struct AllowedActionsScreen: View {
    let store: AppStore
    let scope: AllowedScope
    @State private var list = AllowedList(intro: "", groups: [])
    @State private var confirming: Confirmation?

    struct Confirmation: Identifiable, Equatable {
        var id: String { ids.joined() }
        var ids: [String]
        var subject: String
    }

    private var backend: (any AllowListBackend)? { store.backend as? any AllowListBackend }

    var body: some View {
        Page(title: "Allowed actions", subtitle: subtitle) {
            if list.groups.isEmpty {
                empty
            } else {
                Text(list.intro).type(.labelRegular, Tone.muted).fixedSize(horizontal: false, vertical: true)
                ForEach(list.groups) { group in
                    SectionLabel(title: group.title, link: group.chat == nil ? nil : "Open", action: group.chat.map { chat in { store.open(chat) } })
                        .padding(.top, space(before: group))
                    if !group.entries.isEmpty { entries(group.entries) }
                    if let note = group.note { Text(note).type(.meta, Tone.muted).padding(.top, 8).fixedSize(horizontal: false, vertical: true) }
                }
                Button(revokeAll) { confirming = Confirmation(ids: revocable, subject: "these steps") }
                    .buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
                    .padding(.top, 18)
            }
        }
        .onAppear {
            reload()
            if let id = backend?.confirmOnOpen, let entry = list.groups.flatMap(\.entries).first(where: { $0.id == id }) {
                confirming = Confirmation(ids: [entry.id], subject: entry.subject)
            }
        }
        .bottomSheet(item: $confirming, height: { _ in 420 }) { item in
            ConfirmSheet(icon: .undo, color: Tone.danger, fill: Tone.dangerFill, title: "Ask again for \(item.subject)?", message: "A step that already started finishes.\nThe next \(item.subject == "file edits" ? "edit" : "one") waits for your answer.") {
                EmptyView()
            } buttons: {
                Button("Revoke") {
                    backend?.revoke(item.ids, in: scope)
                    confirming = nil
                    reload()
                }
                .buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
                Button("Keep allowing") { confirming = nil }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
        }
    }

    @ViewBuilder private var empty: some View {
        EmptyState(icon: .shieldCheck, iconColor: Tone.success, title: "Every step asks first", message: "Always allow a file edit and it shows up here.").padding(.top, 83)
        RowGroup([0], id: \.self) { _ in
            Button { store.path.append(.approvals(.risk)) } label: { ListRow(icon: .info, title: "What the risk levels mean") }.buttonStyle(RowButtonStyle())
        }
        .padding(.top, 28)
    }

    private func entries(_ entries: [AllowedList.Entry]) -> some View {
        RowGroup(entries) { entry in
            Button { confirming = Confirmation(ids: [entry.id], subject: entry.subject) } label: {
                ListRow(
                    icon: Self.icon(entry.kind),
                    title: entry.title, subtitle: entry.note, value: entry.id.hasPrefix("always-") ? nil : "Revoke", valueColor: Tone.danger, trailing: .none
                )
            }
            .buttonStyle(RowButtonStyle())
            .disabled(entry.id.hasPrefix("always-"))
        }
    }

    private static func icon(_ kind: AllowedList.Entry.Kind) -> IconName {
        switch kind {
        case .edit: .edit
        case .site: .globe
        case .command: .terminal
        case .payment: .card
        case .password: .key
        }
    }

    private var subtitle: String {
        switch scope {
        case .session(let chat): chat.title
        case .computer: store.computer.name
        }
    }

    private var revokable: [AllowedList.Entry] { list.groups.flatMap(\.entries).filter { !$0.id.hasPrefix("always-") } }
    private var revocable: [String] { revokable.map(\.id) }
    private var revokeAll: String { scope == .computer ? "Revoke all on \(store.computer.name)" : "Revoke all" }

    private func space(before group: AllowedList.Group) -> CGFloat {
        guard let index = list.groups.firstIndex(where: { $0.id == group.id }), index > 0 else { return 14 }
        if scope == .computer { return 18 }
        return list.groups[index - 1].note == nil ? 14 : 16
    }

    private func reload() {
        list = backend?.allowedActions(scope) ?? AllowedList(intro: "", groups: [])
    }
}
