import SwiftUI

/// S01 Home, with its loading (S25) and offline (S09, S10) states.
struct HomeScreen: View {
    let store: AppStore
    let topRequest: Int
    /// The whole list is one tap away.
    private static let shown = 5

    var body: some View {
        let now = store.clock()
        // What a computer that cannot be reached last said.
        let stale = store.computer.status != .online
        TabScreen(store: store, title: "Home", showsHeader: !store.noComputers, topInset: 19, topRequest: topRequest) {
            if store.noComputers {
                NoComputers(
                    pair: store.computersBackend?.canPair == true ? { store.path.append(.upcoming("Pair a computer")) } : nil,
                    how: store.computersBackend?.canPair == true ? { store.path.append(.upcoming("How pairing works")) } : nil
                )
                .padding(.top, 97)
            } else {
                ConnectionBanner(store: store)
                if !store.inbox.isEmpty, !stale {
                    Button { store.tab = .inbox } label: {
                        Banner(icon: .alert, title: Format.needsYou(store.inbox.count), subtitle: Format.waiting(store.inbox), style: .warning)
                    }
                    .buttonStyle(PressableStyle())
                    .accessibilityHint("Opens the Inbox")
                    .padding(.top, 20)
                }
                if !store.loaded {
                    if store.loadFailed { failed } else {
                        skeleton("Monos", rows: 3).padding(.top, 14)
                        skeleton("Recent sessions", rows: 7).padding(.top, 18)
                    }
                } else {
                    lists(now: now, stale: stale)
                }
            }
        }
    }

    @ViewBuilder private func lists(now: Date, stale: Bool) -> some View {
        if !store.shownMonos.isEmpty {
            SectionLabel(title: title("Monos", stale: stale), link: stale ? nil : "See all") { store.path.append(.monos(.list)) }.padding(.top, 28)
            RowGroup(store.shownMonos.prefix(Self.shown)) { mono in
                Button { store.open(mono.chat) } label: { MonoRow(mono: mono, now: now, stale: stale) }.buttonStyle(RowButtonStyle()).modifier(MonoHold(store: store, mono: mono))
            }
        }
        if !store.sessions.isEmpty {
            SectionLabel(title: title("Recent sessions", stale: stale), link: stale ? nil : "See all") { store.tab = .sessions }.padding(.top, 29)
            RowGroup(store.sessions.sorted { $0.at > $1.at }.prefix(Self.shown)) { session in
                Button { store.open(session.chat) } label: { SessionRow(session: session, now: now, stale: stale) }.buttonStyle(RowButtonStyle())
            }
        }
        if store.monos.isEmpty && store.sessions.isEmpty {
            EmptyState(icon: .terminal, title: "Nothing here yet", message: "Monos and sessions this phone may see show up here.").padding(.top, 80)
        }
    }

    private func title(_ name: String, stale: Bool) -> String {
        guard stale else { return name }
        if store.computer.status == .noRelay, let at = store.savedAt { return "\(name), saved at \(at.formatted(.dateTime.hour(.defaultDigits(amPM: .omitted)).minute()))" }
        return "\(name), saved copy"
    }

    @ViewBuilder private var failed: some View {
        EmptyState(icon: .warning, iconColor: Tone.warning, title: "Could not load your workspace", message: "\(store.computer.name) is connected but did not answer. Try again.")
            .padding(.top, 43)
        VStack(spacing: 10) {
            Button { Task { await store.backend?.refresh() } } label: { Label { Text("Try again") } icon: { Icon(.refresh, size: 18) } }
                .buttonStyle(PillButtonStyle(height: 50))
            Button("Switch computer") {
                if store.computersBackend != nil { store.sessionSheet = .switchComputer } else { store.backend?.switchComputer() }
            }
            .buttonStyle(PillButtonStyle(variant: .ghost))
        }
        .padding(.top, 24)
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
