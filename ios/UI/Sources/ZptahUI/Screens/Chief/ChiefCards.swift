import SwiftUI

/// One command of the Chief. In its chat the waiting card offers Edit and Send; in the list, Cancel and Send.
struct ChiefCard: View {
    let store: AppStore
    let proposal: ChiefProposal
    /// The Chief's name when the card sits in its chat.
    var chief: String?
    @State private var draft: String?
    @State private var busy = false
    @State private var failure: String?

    var body: some View {
        let large = chief != nil && proposal.open
        VStack(alignment: .leading, spacing: large ? 12 : 9) {
            HStack(spacing: 8) {
                Text(chief.map { proposal.route(from: $0) } ?? proposal.route).type(.metaMedium, Tone.muted).lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                StatusPill(text: state.0, style: state.1)
            }
            .frame(minHeight: 24)
            if let text = draft {
                TextField("Command text", text: Binding(get: { text }, set: { draft = $0 }), axis: .vertical)
                    .type(.body)
                    .padding(12)
                    .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous).strokeBorder(Tone.border))
            } else {
                Text(proposal.instruction).type(large ? .body : .labelRegular, chief != nil && !proposal.open ? Tone.soft : Tone.text)
                    .textSelection(.enabled)
            }
            if let note = proposal.note { Text(note).type(.meta, Tone.muted) }
            if proposal.open { actions }
            if let failure { Text(failure).type(.meta, Tone.danger) }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, large ? 16 : 14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
    }

    private var state: (String, StatusPill.Style) {
        switch proposal.state {
        case "awaitingOwner": ("Waiting for you", .warning)
        case "queuedAtMono", "queuedInSession", "queuedAtPeer": ("Queued", .info)
        case "queuedOffline": ("Not sent yet", .info)
        case "awaitingReconfirm": ("Confirm again", .warning)
        case "sent": ("Sent", .success)
        case "refused": ("Refused", .danger)
        case "failed": ("Failed", .danger)
        case "notAttempted": ("Not sent", .neutral)
        case "cancelled": ("Cancelled", .neutral)
        default: ("Unknown", .neutral)
        }
    }

    @ViewBuilder private var actions: some View {
        let control = store.canAnswerNow
        let sends = control && store.chiefCommands?.allowsSend == true && !proposal.remote
        if !control || proposal.remote {
            Text(proposal.remote ? "Confirm on the primary desktop." : "Confirm on \(store.computer.name).").type(.meta, Tone.muted)
        } else {
            if !sends { Text("Sending from a phone is off. Confirm on \(store.computer.name).").type(.meta, Tone.muted) }
            HStack(spacing: 9) {
                if let text = draft {
                    Button("Discard") { draft = nil; failure = nil }.buttonStyle(PillButtonStyle(variant: .secondary))
                    Button("Save") { run(.edit(text)) }.buttonStyle(PillButtonStyle(variant: sends ? .secondary : .primary))
                        .disabled(busy || text.trimmingCharacters(in: .whitespaces).isEmpty || text == proposal.instruction)
                } else if chief != nil {
                    Button("Edit") { draft = proposal.instruction }.buttonStyle(PillButtonStyle(variant: .secondary))
                } else {
                    Button("Cancel") { run(.cancel) }.buttonStyle(PillButtonStyle(variant: .secondary)).disabled(busy)
                }
                if sends {
                    Button("Send") { run(.send(instruction: draft == proposal.instruction ? nil : draft)) }
                        .buttonStyle(PillButtonStyle())
                        .disabled(busy || draft?.trimmingCharacters(in: .whitespaces).isEmpty == true)
                }
            }
        }
    }

    private func run(_ action: ChiefCommandAction) {
        guard let backend = store.chiefBackend, !busy else { return }
        busy = true
        failure = nil
        Task {
            defer { busy = false }
            do {
                let answered = try await backend.chief(action, on: proposal)
                draft = nil
                if let at = store.chiefCommands?.proposals.firstIndex(where: { $0.id == answered.id }) { store.chiefCommands?.proposals[at] = answered }
            } catch {
                failure = error.localizedDescription
            }
            await store.refreshChiefCommands()
        }
    }
}

/// S37: under the Chief's messages, the commands that wait, the last one that went out, and where it runs.
struct ChiefChatCards: View {
    let store: AppStore
    let name: String

    var body: some View {
        let all = store.chiefCommands?.proposals ?? []
        // Oldest first, the newest next to the box; the rest is on the Commands page.
        let waiting = all.filter(\.open).reversed()
        let shown = Array(waiting) + Array(all.filter { !$0.open }.prefix(1))
        VStack(alignment: .leading, spacing: 14) {
            ForEach(shown) { proposal in ChiefCard(store: store, proposal: proposal, chief: name) }
            if store.chiefCommands != nil {
                VStack(alignment: .leading, spacing: 0) {
                    SectionLabel(title: "Status")
                    Card {
                        ListRow(icon: .computer, title: "Runs on", value: store.computer.name, trailing: .none)
                        RowDivider()
                        Button { store.path.append(.chief(.commands)) } label: {
                            ListRow(icon: .list, title: "Open commands", value: "\(store.chiefCommands?.openCount ?? 0)", trailing: .none)
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                }
            }
        }
        .task { await store.watchChiefCommands() }
    }
}
