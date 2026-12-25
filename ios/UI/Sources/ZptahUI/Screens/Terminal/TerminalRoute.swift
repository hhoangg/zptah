import SwiftUI

/// The pages of part 4.5 terminal. Add the page to `TerminalDestination`; nothing outside this folder changes.
public enum TerminalRoute: Hashable, Sendable {
    case list
    case open(project: String)
    case screen(id: String)
    /// S206, the sample app only.
    case refusals
}

struct TerminalDestination: View {
    let store: AppStore
    let route: TerminalRoute

    var body: some View {
        switch route {
        case .list: TerminalListScreen(store: store)
        case .open(let project): TerminalOpenScreen(store: store, project: project)
        case .screen(let id): TerminalScreen(store: store, id: id)
        case .refusals: TerminalRefusalsScreen(store: store)
        }
    }
}
