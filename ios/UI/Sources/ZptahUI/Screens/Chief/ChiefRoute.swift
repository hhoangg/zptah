import SwiftUI

/// The pages of part 3.7 Chief. Add the page to `ChiefDestination`; nothing outside this folder changes.
public enum ChiefRoute: Hashable, Sendable {
    case chat
    case commands
    case details
    case machines
}

struct ChiefDestination: View {
    let store: AppStore
    let route: ChiefRoute

    var body: some View {
        switch route {
        case .chat: ChatScreen(store: store, ref: ChatRef(.mono, id: Chief.id, title: store.chief?.name ?? "Chief"))
        case .commands: ChiefCommandsScreen(store: store)
        case .details: ChiefDetailsScreen(store: store)
        case .machines: ChiefMachinesScreen(store: store)
        }
    }
}

/// S169: every command the Chief proposed lately.
struct ChiefCommandsScreen: View {
    let store: AppStore

    var body: some View {
        let commands = store.chiefCommands
        let waiting = commands?.openCount ?? 0
        Page(title: "Commands", subtitle: "\(store.chief?.name ?? "Chief") · \(waiting) \(waiting == 1 ? "waits" : "wait") for you") {
            VStack(spacing: 10) {
                ForEach(commands?.proposals ?? []) { proposal in ChiefCard(store: store, proposal: proposal) }
            }
            if let commands, commands.proposals.isEmpty { FootNote("The Chief has proposed no commands.").padding(.top, 8) }
            if commands == nil {
                HStack(spacing: 8) { Spinner(); Text("Asking \(store.computer.name)…").type(.meta, Tone.muted) }.frame(maxWidth: .infinity, minHeight: 60)
            }
        }
        .task { await store.watchChiefCommands() }
    }
}
