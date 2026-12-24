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
                    pair: store.computersBackend?.canPair == true ? { store.path.append(.pairing(.pair)) } : nil,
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
                if readOnly {
                    readOnlyBanner.padding(.top, 14)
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

    private var readOnly: Bool { store.loaded && store.computer.status == .online && !store.computer.canControl }

    private var readOnlyBanner: some View {
        let ask = store.controlRequest != nil
        let banner = Banner(icon: .keyhole, title: "This phone can only read",
                            subtitle: ask ? "Ask \(store.computer.name) for Control to send." : "Choose Control for it on \(store.computer.name) to send.",
                            style: .info, action: ask ? "Ask" : nil)
        return Group {
            if ask {
                Button { store.showsControlRequest = true } label: { banner }.buttonStyle(PressableStyle())
            } else {
                banner
            }
        }
    }

    @ViewBuilder private func lists(now: Date, stale: Bool) -> some View {
        if !store.shownMonos.isEmpty {
            SectionLabel(title: title("Monos", stale: stale), link: stale || readOnly ? nil : "See all") { store.path.append(.monos(.list)) }.padding(.top, readOnly ? 16 : 28)
            RowGroup(store.shownMonos.prefix(Self.shown)) { mono in
                Button { store.open(mono.chat) } label: { MonoRow(mono: mono, now: now, stale: stale) }.buttonStyle(RowButtonStyle()).modifier(MonoHold(store: store, mono: mono))
            }
        }
        if !store.sessions.isEmpty, !Look.shared.monosOnly {
            SectionLabel(title: title("Recent sessions", stale: stale), link: stale || readOnly ? nil : "See all") { store.tab = .sessions }.padding(.top, readOnly ? 14 : 29)
            RowGroup(store.sessions.sorted { $0.at > $1.at }.prefix(Self.shown)) { session in
                Button { store.open(session.chat) } label: { SessionRow(session: session, now: now, stale: stale) }.buttonStyle(RowButtonStyle())
            }
        }
        if !store.nextSteps.isEmpty, !stale {
            SectionLabel(title: "Next").padding(.top, 14)
            RowGroup(store.nextSteps, id: \.self) { step in
                Button {
                    switch step {
                    case .notifications: store.turnOnNotifications?()
                    case .selection: store.path.append(.pairing(.selection))
                    }
                } label: {
                    switch step {
                    case .notifications: ListRow(icon: .bell, title: "Turn on notifications")
                    case .selection: ListRow(icon: .folder, title: "Change what this phone shows")
                    }
                }
                .buttonStyle(RowButtonStyle())
            }
        }
        if store.monos.isEmpty && store.sessions.isEmpty {
            if store.selectionBackend != nil, !stale {
                EmptyState(icon: .folder, title: "Make yourself at home", message: "This phone does not show any projects or Monos yet.", spacing: 10, width: 260)
                    .padding(.top, 53)
                VStack(spacing: 10) {
                    Button { store.path.append(.pairing(.selection)) } label: { Label { Text("Choose projects") } icon: { Icon(.folder, size: 18) } }
                        .buttonStyle(PillButtonStyle(height: 50))
                    Button("Refresh") { Task { await store.backend?.refresh() } }.buttonStyle(PillButtonStyle(variant: .ghost))
                }
                .padding(.top, 24)
            } else {
                EmptyState(icon: .terminal, title: "Nothing here yet", message: "Monos and sessions this phone may see show up here.").padding(.top, 80)
            }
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
