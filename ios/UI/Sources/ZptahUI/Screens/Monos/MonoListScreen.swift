import SwiftUI

/// S40 All Monos.
struct MonoListScreen: View {
    let store: AppStore

    var body: some View {
        let now = store.clock()
        let hidden = store.monos.filter { store.hiddenMonos.contains($0.id) }.count
        Page(title: "Monos", subtitle: store.computer.name, action: store.canAnswerNow && store.monosBackend != nil ? (.add, "New Mono", { store.path.append(.monos(.create)) }) : nil) {
            let rows = (store.chief.map { [$0] } ?? []) + store.shownMonos
            if rows.isEmpty {
                EmptyState(icon: .bot, title: "No Monos", message: "Monos this phone may see show up here.").padding(.top, 80)
            } else {
                RowGroup(rows) { mono in
                    Button {
                        if mono.id == store.chief?.id { store.path.append(.chief(.chat)) } else { store.open(mono.chat) }
                    } label: {
                        MonoRow(mono: mono, now: now, stale: store.computer.status != .online)
                    }
                    .buttonStyle(RowButtonStyle())
                    .modifier(MonoHold(store: store, mono: mono.id == store.chief?.id ? nil : mono))
                }
                .padding(.top, 0)
            }
            if hidden > 0 {
                Card {
                    Button { store.path.append(.monos(.hidden)) } label: { ListRow(icon: .eye, title: "Hidden", value: "\(hidden)") }
                        .buttonStyle(RowButtonStyle())
                }
                .padding(.top, 18)
            }
            if !store.shownMonos.isEmpty {
                FootNote("Hold a Mono to mark it unread, hide it or reset its conversation.").padding(.top, 18)
            }
        }
    }
}

/// Holding a Mono's row opens its actions.
struct MonoHold: ViewModifier {
    let store: AppStore
    let mono: MonoSummary?

    func body(content: Content) -> some View {
        if let mono {
            content
                .simultaneousGesture(LongPressGesture(minimumDuration: 0.45).onEnded { _ in store.monoSheet = .actions(mono) })
                .accessibilityAction(named: "Actions") { store.monoSheet = .actions(mono) }
        } else {
            content
        }
    }
}

/// S166 Hidden Monos.
struct HiddenMonosScreen: View {
    let store: AppStore

    var body: some View {
        let now = store.clock()
        let hidden = store.monos.filter { store.hiddenMonos.contains($0.id) }
        Page(title: "Hidden Monos", subtitle: "Only on this phone") {
            if hidden.isEmpty {
                FootNote("No Mono is hidden.")
            } else {
                RowGroup(hidden) { mono in
                    Button { store.setHidden(false, mono: mono.id) } label: { MonoRow(mono: mono, now: now) }
                        .buttonStyle(RowButtonStyle())
                        .accessibilityHint("Shows it again")
                }
                FootNote("Tap a Mono to show it again. Hidden Monos keep working.").padding(.top, 18)
            }
        }
    }
}
