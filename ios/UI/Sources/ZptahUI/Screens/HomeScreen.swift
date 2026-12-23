import SwiftUI

/// S01 Home, with its loading (S25) and offline (S09, S10) states.
struct HomeScreen: View {
    let store: AppStore
    let topRequest: Int
    /// The whole list is one tap away.
    private static let shown = 5

    var body: some View {
        let now = store.clock()
        TabScreen(store: store, title: "Home", topRequest: topRequest) {
            ConnectionBanner(store: store)
            if !store.inbox.isEmpty {
                Button { store.tab = .inbox } label: {
                    Banner(icon: .alert, title: Format.needsYou(store.inbox.count), subtitle: Format.waiting(store.inbox), style: .warning)
                }
                .buttonStyle(PressableStyle())
                .accessibilityHint("Opens the Inbox")
                .padding(.top, 20)
            }
            if !store.loaded {
                skeleton("Monos", rows: 3).padding(.top, 28)
                skeleton("Recent sessions", rows: 5).padding(.top, 29)
            } else {
                if !store.monos.isEmpty {
                    SectionLabel(title: "Monos", link: "See all") { store.path.append(.upcoming("All Monos")) }.padding(.top, 28)
                    RowGroup(store.monos.prefix(Self.shown)) { mono in
                        Button { store.open(mono.chat) } label: { MonoRow(mono: mono, now: now) }.buttonStyle(RowButtonStyle())
                    }
                }
                if !store.sessions.isEmpty {
                    SectionLabel(title: "Recent sessions", link: "See all") { store.tab = .sessions }.padding(.top, 29)
                    RowGroup(store.sessions.sorted { $0.at > $1.at }.prefix(Self.shown)) { session in
                        Button { store.open(session.chat) } label: { SessionRow(session: session, now: now) }.buttonStyle(RowButtonStyle())
                    }
                }
                if store.monos.isEmpty && store.sessions.isEmpty {
                    EmptyState(icon: .terminal, title: "Nothing here yet", message: "Monos and sessions this phone may see show up here.").padding(.top, 80)
                }
            }
        }
    }

    private func skeleton(_ title: String, rows: Int) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionLabel(title: title)
            RowGroup(Array(0..<rows), id: \.self) { _ in SkeletonRow() }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Loading \(title)")
    }
}
