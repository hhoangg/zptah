import SwiftUI

/// S151: one computer linked to the one shown. Moving and revoking need a passkey check, which only an app with
/// `canManageLinks` can do.
struct LinkedComputerScreen: View {
    let store: AppStore
    let peer: String
    @Environment(\.dismiss) private var dismiss

    private struct Fact: Identifiable {
        let icon: IconName
        let title: String
        var value: String?
        var pill: (String, StatusPill.Style)?
        var id: String { title }
    }

    var body: some View {
        let found = store.peers.first { $0.id == peer }
        Page(title: found?.name ?? "Linked computer", subtitle: "Linked to \(store.computer.name)") {
            if let found {
                content(found)
            } else {
                EmptyState(icon: .link, title: "Not linked any more", message: "This link is gone.").padding(.top, 80)
            }
        }
    }

    @ViewBuilder private func content(_ peer: LinkedPeer) -> some View {
        RowGroup(facts(peer)) { fact in
            ListRow(icon: fact.icon, title: fact.title, value: fact.value, pill: fact.pill, trailing: .none)
        }
        if !peer.monos.isEmpty {
            SectionLabel(title: "Monos there").padding(.top, 18)
            RowGroup(peer.monos) { MonoRow(mono: $0, now: store.clock(), stale: true) }
        }
        let manages = store.computersBackend?.canManageLinks == true
        if manages {
            RowGroup([false, true], id: \.self) { revoke in
                Button { store.sessionSheet = revoke ? .revokeLink(peer) : .linkComputer } label: {
                    ListRow(icon: revoke ? .trash : .refresh, title: revoke ? "Revoke the link" : "Move the link to another computer",
                            iconColor: revoke ? Tone.danger : Tone.text, titleColor: revoke ? Tone.danger : Tone.text, trailing: .none)
                }
                .buttonStyle(RowButtonStyle())
            }
            .padding(.top, 18)
        }
        Text(manages ? "Commands to other machines are confirmed on the primary desktop."
             : "Linking, moving and revoking need a passkey check. Do them in the web app. Commands to other machines are confirmed on the primary desktop.")
            .type(.meta, Tone.muted).padding(.top, 18)
    }

    private func facts(_ peer: LinkedPeer) -> [Fact] {
        let state: (String, StatusPill.Style) = switch peer.state {
        case .confirmed: ("Confirmed", .success)
        case .pending: ("Pending", .warning)
        case .revoked: ("Revoked", .danger)
        }
        var facts = [
            Fact(icon: .link, title: "State", pill: state),
            Fact(icon: .shield, title: "Can do", value: peer.canCommand ? "Can command" : "Read only"),
        ]
        if let asOf = peer.asOf {
            facts.append(Fact(icon: .bot, title: "Monos", value: "As of \(asOf)"))
            facts.append(Fact(icon: .terminal, title: "Sessions", value: "As of \(asOf)"))
        }
        return facts
    }
}

/// S152
struct RevokeLinkSheet: View {
    let store: AppStore
    let peer: LinkedPeer
    let close: () -> Void

    var body: some View {
        ConfirmSheet(icon: .link, color: Tone.danger, fill: Tone.dangerFill, title: "Revoke the link with \(peer.name)?",
                     message: "It can no longer read \(store.computer.name). Linking again needs a new confirmation there.") {
            EmptyView()
        } buttons: {
            Button {
                close()
                Task {
                    do {
                        try await store.computersBackend?.revoke(peer)
                        store.path.removeAll { $0 == .computers(.linked(peer: peer.id)) }
                    } catch {
                        store.toast = error.localizedDescription
                    }
                }
            } label: {
                Label { Text("Revoke with passkey") } icon: { Icon(.fingerprint, size: 18) }
            }
            .buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
            Button("Keep the link", action: close).buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        }
    }
}

/// S153
struct LinkComputerSheet: View {
    let store: AppStore
    let close: () -> Void
    @State private var chosen: String?

    var body: some View {
        let name = store.computer.name
        let others = store.computers.first { $0.shown }.map { shown in
            store.allComputers.filter { $0.id != shown.id }
        } ?? store.allComputers
        SheetScaffold(title: "Link a computer", done: nil, cancel: ("Cancel", close), onDone: close) {
            VStack(alignment: .leading, spacing: 0) {
                Text("It sees the status of \(name) and starts as read only. You confirm it on \(name).")
                    .type(.body, Tone.soft).multilineTextAlignment(.center).frame(maxWidth: .infinity)
                SectionLabel(title: "Which computer may read \(name)").padding(.top, 18)
                RowGroup(others, id: \.id, fill: Tone.raised) { card in
                    let linked = store.peers.contains { $0.desktopId == card.id }
                    Button { if !linked { chosen = card.id } } label: {
                        MachineRow(icon: card.icon, name: card.name, note: linked ? "Already linked" : card.note, dot: card.dot, checked: chosen == card.id, ground: Tone.raised)
                    }
                    .buttonStyle(RowButtonStyle())
                }
                Button {
                    guard let id = chosen ?? others.first(where: { card in !store.peers.contains { $0.desktopId == card.id } })?.id else { return }
                    close()
                    Task {
                        do { try await store.computersBackend?.link(id) } catch { store.toast = error.localizedDescription }
                    }
                } label: {
                    Label { Text("Allow with passkey") } icon: { Icon(.fingerprint, size: 18) }
                }
                .buttonStyle(PillButtonStyle(height: 50))
                .padding(.top, 18)
                Text("A ticket shows once after this. It works once, for 10 minutes.").type(.meta, Tone.muted).padding(.top, 10)
            }
        }
    }
}
