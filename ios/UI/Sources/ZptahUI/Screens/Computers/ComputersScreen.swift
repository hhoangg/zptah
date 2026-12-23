import SwiftUI

/// S19: the computers of the account, and what is linked to the one shown.
struct ComputersScreen: View {
    let store: AppStore
    @State private var chosen: ComputerCard?

    var body: some View {
        let backend = store.computersBackend
        let several = store.computers.count > 1
        let pairs = backend?.canPair == true && several
        Page(title: "Computers", action: pairs ? (.add, "Pair a computer", { pair() }) : nil) {
            if store.computers.isEmpty {
                RowGroup(Array(0..<3), id: \.self) { _ in SkeletonRow() }
            } else {
                // Alone on the page, the computer shown needs no words about switching (S153).
                if several { Text("Switch the computer this phone shows.").type(.body, Tone.muted).padding(.bottom, 14) }
                RowGroup(store.computers) { card in
                    Button { chosen = card } label: {
                        MachineRow(icon: card.icon, name: card.name, note: several ? card.note : card.brief, dot: card.dot)
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
            if !store.peers.isEmpty, several {
                SectionLabel(title: "Linked to \(store.computer.name)").padding(.top, 18)
                RowGroup(store.peers) { peer in
                    Button { store.path.append(.computers(.linked(peer: peer.id))) } label: {
                        ListRow(icon: .link, title: peer.name, subtitle: Self.about(peer), pill: Self.pill(peer))
                    }
                    .buttonStyle(RowButtonStyle())
                }
                Text("Commands to other machines are confirmed on the primary desktop.").type(.meta, Tone.muted).padding(.top, 18)
            }
        } footer: {
            if pairs {
                Button(action: pair) { Label { Text("Pair a computer") } icon: { Icon(.qr, size: 18) } }
                    .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                    .padding(.horizontal, Metric.margin)
                    .padding(.bottom, 14)
            }
        }
        .confirmationDialog(chosen?.name ?? "", isPresented: Binding(get: { chosen != nil }, set: { if !$0 { chosen = nil } }), titleVisibility: .visible, presenting: chosen) { card in
            if card.shown {
                Button("Health") { store.path.append(.computers(.health)) }
            } else {
                Button("Show this computer") { store.computersBackend?.show(computer: card.id) }
            }
            Button("Name and look") { store.path.append(.computers(.edit(computer: card.id))) }
        }
        .task { await store.computersBackend?.loadComputers() }
        .refreshable { await store.computersBackend?.loadComputers() }
    }

    private func pair() { store.path.append(.upcoming("Pair a computer")) }

    private static func about(_ peer: LinkedPeer) -> String {
        if peer.state == .pending { return "Waiting for confirmation there" }
        guard let asOf = peer.asOf else { return "Nothing read from it yet" }
        return "Monos as of \(asOf)"
    }

    private static func pill(_ peer: LinkedPeer) -> (String, StatusPill.Style) {
        switch peer.state {
        case .pending: ("Pending", .warning)
        case .revoked: ("Revoked", .danger)
        case .confirmed: peer.canCommand ? ("Can command", .success) : ("Read only", .neutral)
        }
    }
}

/// S145: the computer of the header, and the others.
struct SwitchComputerSheet: View {
    let store: AppStore
    let close: () -> Void

    var body: some View {
        SheetScaffold(title: "Switch computer", onDone: close) {
            VStack(alignment: .leading, spacing: 16) {
                if store.computers.isEmpty {
                    RowGroup(Array(0..<3), id: \.self, fill: Tone.raised) { _ in SkeletonRow() }
                } else {
                    RowGroup(store.computers, id: \.id, fill: Tone.raised) { card in
                        Button {
                            close()
                            if !card.shown { store.computersBackend?.show(computer: card.id) }
                        } label: {
                            MachineRow(icon: card.icon, name: card.name, note: card.brief, dot: card.dot, ground: Tone.raised)
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                }
                RowGroup([0], id: \.self, fill: Tone.raised) { _ in
                    Button {
                        close()
                        store.path.append(.computers(.list))
                    } label: {
                        ListRow(icon: .settings, title: "Manage computers")
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
        }
        .task { await store.computersBackend?.loadComputers() }
    }
}
