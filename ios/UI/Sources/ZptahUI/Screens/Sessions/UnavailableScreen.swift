import SwiftUI

/// S197: a session that cannot be shown.
struct UnavailableScreen: View {
    let store: AppStore

    var body: some View {
        Page(title: "Session") {
            SectionLabel(title: "Instead of the chat").padding(.top, 2)
            VStack(spacing: 12) {
                UnavailableBanner(reason: .notAvailable)
                UnavailableBanner(reason: .notSelected)
            }
            SectionLabel(title: "When you start a new one").padding(.top, 20)
            VStack(spacing: 12) {
                Banner(icon: .cloudOff, title: "No cloud is ready", subtitle: "Sessions start on \(store.computer.name).", style: .warning)
                Banner(icon: .keyhole, title: "Cloud start is off", subtitle: "Turn it on in \(store.computer.name)'s settings.", style: .warning)
                Banner(icon: .warning, title: "This place cannot be used", subtitle: "Pick another one under Where it runs.", style: .danger)
            }
        } footer: {
            BackToSessions(store: store)
        }
    }
}

struct UnavailableBanner: View {
    let reason: ChatStore.Unavailable

    var body: some View {
        switch reason {
        case .notAvailable: Banner(icon: .terminal, title: "This session is not available", subtitle: "It was deleted or is not shared here.", style: .warning)
        case .notSelected: Banner(icon: .folder, title: "Not on this phone's projects", subtitle: "Choose the project in Settings.", style: .warning)
        }
    }
}

struct BackToSessions: View {
    let store: AppStore

    var body: some View {
        Button("Back to Sessions") {
            store.path.removeAll()
            store.tab = .sessions
        }
        .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
        .padding(.horizontal, Metric.margin)
        .padding(.bottom, 8)
    }
}
