import SwiftUI

/// The pages of part 3.6 Monos. Add the page to `MonosDestination`; nothing outside this folder changes.
public enum MonosRoute: Hashable, Sendable {
    case list
    case hidden
    case create
    /// "Let Scout use the browser", after creating it.
    case createBrowser(mono: String)
    case details(mono: String)
    case file(mono: String, file: MonoFile)
    case habit(mono: String, habit: String)
    case tasks(mono: String)
    case log(mono: String)
    case sessions(mono: String)
    case edit(mono: String)
    case browser(mono: String)
    /// The states of a Mono that cannot be shown or changed, side by side (S168, samples only).
    case problems(mono: String)
}

struct MonosDestination: View {
    let store: AppStore
    let route: MonosRoute

    var body: some View {
        switch route {
        case .list: MonoListScreen(store: store)
        case .hidden: HiddenMonosScreen(store: store)
        case .create: MonoCreateScreen(store: store)
        case .createBrowser(let mono): MonoCreateBrowserScreen(store: store, mono: mono)
        case .details(let mono): MonoDetailsScreen(store: store, mono: mono)
        case .file(let mono, let file): MonoFileScreen(store: store, mono: mono, file: file)
        case .habit(let mono, let habit): MonoHabitScreen(store: store, mono: mono, habit: habit)
        case .tasks(let mono): MonoTasksScreen(store: store, mono: mono)
        case .log(let mono): MonoLogScreen(store: store, mono: mono)
        case .sessions(let mono): MonoSessionsScreen(store: store, mono: mono)
        case .edit(let mono): MonoEditScreen(store: store, mono: mono)
        case .browser(let mono): MonoBrowserScreen(store: store, mono: mono)
        case .problems(let mono): MonoProblemsScreen(store: store, mono: mono)
        }
    }
}
