import SwiftUI

/// S171: the other machines the Chief reads, from what the primary desktop keeps. Nothing here talks to them.
struct ChiefMachinesScreen: View {
    let store: AppStore
    @State private var machines: [ChiefMachine]?
    @State private var chosen: String?
    @State private var failure: String?
    @State private var reload = 0

    var body: some View {
        Page(title: "Machines", subtitle: "\(store.chief?.name ?? "Chief") · \(store.computer.name)", action: (.refresh, "Refresh", { reload += 1 })) {
            if let failure {
                Banner(icon: .warning, title: "Could not load", subtitle: failure, style: .danger)
            } else if let machines {
                content(machines)
            } else {
                HStack(spacing: 8) { Spinner(); Text("Asking \(store.computer.name)…").type(.meta, Tone.muted) }.frame(maxWidth: .infinity, minHeight: 60)
            }
        }
        .task(id: reload) {
            guard let backend = store.chiefBackend else { failure = "Not available on this computer."; return }
            failure = nil
            do { machines = try await backend.chiefMachineList() } catch { failure = error.localizedDescription }
        }
    }

    @ViewBuilder private func content(_ machines: [ChiefMachine]) -> some View {
        if machines.isEmpty { FootNote("No other machines are linked.") }
        VStack(spacing: 14) {
            ForEach(machines) { machine in
                Card {
                    Button { chosen = machine.id } label: {
                        ListRow(icon: machine.isServer ? .server : .computer, title: machine.name, subtitle: machine.note,
                                pill: (machine.state, style(machine.tone)))
                    }
                    .buttonStyle(RowButtonStyle())
                    ForEach(machine.monos) { mono in
                        RowDivider()
                        remote(mono)
                    }
                }
            }
        }
        if let machine = machines.first(where: { $0.id == chosen }) ?? machines.first(where: { !$0.sessions.isEmpty }), !machine.sessions.isEmpty {
            SectionLabel(title: "Sessions on \(machine.name)").padding(.top, 14)
            RowGroup(machine.sessions) { session in
                HStack(spacing: 12) {
                    Group {
                        if session.busy { Spinner() } else { Icon(.chat, size: 18).foregroundStyle(Tone.muted) }
                    }
                    .frame(width: 34, height: 34)
                    .background(Tone.raised, in: Circle())
                    VStack(alignment: .leading, spacing: 1) {
                        Text(session.title).type(.row).lineLimit(1)
                        Text(session.place).type(.meta, Tone.muted).lineLimit(1)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    VStack(alignment: .trailing, spacing: 2) {
                        Text(session.busy ? "Busy" : "Idle").type(.metaMedium, session.busy ? Tone.accent : Tone.muted)
                        Text(session.age).type(.caption, Tone.muted)
                    }
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 68)
                .accessibilityElement(children: .combine)
            }
        }
        FootNote("Commands to other machines are confirmed on the primary desktop.").padding(.top, 12)
    }

    private func remote(_ mono: ChiefMachine.RemoteMono) -> some View {
        HStack(spacing: 14) {
            Group {
                if let look = mono.look { PixelMono(look) } else { Icon(.bot, size: 26).foregroundStyle(Tone.muted) }
            }
            .frame(width: 44, height: 44)
            VStack(alignment: .leading, spacing: 2) {
                Text(mono.name).type(.headline).lineLimit(1)
                Text(mono.line).type(.meta, mono.working ? Tone.accent : Tone.muted).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .trailing, spacing: 4) {
                if let age = mono.age { Text(age).type(.caption, Tone.muted) }
                if mono.working { Spinner() }
            }
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 76)
        .accessibilityElement(children: .combine)
    }

    private func style(_ tone: ChiefMachine.Tone) -> StatusPill.Style {
        switch tone {
        case .good: .success
        case .neutral: .neutral
        case .warning: .warning
        case .bad: .danger
        }
    }
}
