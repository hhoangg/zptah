import SwiftUI

/// S13: the account has no computer. Only what the app can do gets a button.
struct NoComputers: View {
    var pair: (() -> Void)?
    var how: (() -> Void)?
    var retry: (() -> Void)?

    var body: some View {
        VStack(spacing: 0) {
            EmptyState(icon: .computer, title: "Pair your first computer", message: "Open zptah on your computer and choose Settings, then Web app.")
            VStack(spacing: 10) {
                if let pair {
                    Button(action: pair) { Label { Text("Pair a computer") } icon: { Icon(.qr, size: 18) } }.buttonStyle(PillButtonStyle(height: 50))
                }
                if let how { Button("How pairing works", action: how).buttonStyle(PillButtonStyle(variant: .ghost)) }
                if let retry {
                    Button(action: retry) { Label { Text("Check again") } icon: { Icon(.refresh, size: 18) } }.buttonStyle(PillButtonStyle(height: 50))
                }
            }
            .padding(.top, 28)
        }
    }
}

/// S13 as a whole screen, for the app before a computer is chosen.
public struct NoComputersView: View {
    let retry: () async -> Void

    public init(retry: @escaping () async -> Void) { self.retry = retry }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text("Home").type(.display).accessibilityAddTraits(.isHeader)
                NoComputers(retry: { Task { await retry() } }).padding(.top, 96)
            }
            .padding(.horizontal, Metric.margin)
            .padding(.top, 15)
        }
        .refreshable { await retry() }
        .background(Tone.background.ignoresSafeArea())
        .preferredColorScheme(.dark)
        .tint(Tone.accent)
    }
}

/// S146 and S147: this app or the computer is too old to talk to the other.
public struct TooOldView: View {
    public enum Side: Hashable, Sendable {
        case app
        case computer(name: String, version: String?)
    }

    let side: Side
    var update: (() -> Void)?
    var retry: (() -> Void)?
    let switchComputer: () -> Void
    /// Features that alone need the update (S147), for the sample app.
    var features: [(IconName, String, String)] = []

    public init(side: Side, update: (() -> Void)? = nil, retry: (() -> Void)? = nil, switchComputer: @escaping () -> Void) {
        self.side = side
        self.update = update
        self.retry = retry
        self.switchComputer = switchComputer
    }

    public var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                switch side {
                case .app: app
                case .computer(let name, _): computer(name)
                }
            }
            .padding(.horizontal, Metric.margin)
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .safeAreaInset(edge: .top, spacing: 0) { header }
        .safeAreaInset(edge: .bottom, spacing: 0) { footer }
        .background(Tone.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .preferredColorScheme(.dark)
        .tint(Tone.accent)
    }

    private var header: some View {
        var title = "zptah", subtitle: String?
        if case .computer(let name, let version) = side {
            title = name
            subtitle = version.map { "zptah \($0)" }
        }
        var header = PageHeader(title: title, subtitle: subtitle)
        header.back = switchComputer
        return header
    }

    @ViewBuilder private var app: some View {
        EmptyState(icon: .cloudDownload, iconColor: Tone.accent, title: "Update zptah to continue", message: "This version is too old to talk to your computer.")
            .padding(.top, 101)
        VStack(spacing: 10) {
            if let update {
                Button(action: update) { Label { Text("Update zptah") } icon: { Icon(.download, size: 18) } }.buttonStyle(PillButtonStyle(height: 50))
            }
            Button("Switch computer", action: switchComputer).buttonStyle(PillButtonStyle(variant: .ghost))
        }
        .padding(.top, 24)
        Text(update == nil ? "Install the newer build of zptah on this phone. Your chats are on the computer, so nothing is lost." : "Your chats are on the computer. Nothing is lost.")
            .type(.meta, Tone.muted).frame(maxWidth: .infinity, alignment: .leading).padding(.top, 20)
    }

    @ViewBuilder private func computer(_ name: String) -> some View {
        EmptyState(icon: .computer, iconColor: Tone.warning, title: "Update zptah on \(name)", message: "This phone needs a newer version there before it can connect.")
            .padding(.top, 51)
        if !features.isEmpty {
            SectionLabel(title: "Or only one feature is missing").frame(maxWidth: .infinity, alignment: .leading).padding(.top, 34)
            VStack(spacing: 12) {
                ForEach(features, id: \.1) { Banner(icon: $0.0, title: $0.1, subtitle: $0.2, style: .warning) }
            }
        }
    }

    @ViewBuilder private var footer: some View {
        if case .computer = side {
            VStack(spacing: 10) {
                if let retry {
                    Button(action: retry) { Label { Text("Try again") } icon: { Icon(.refresh, size: 18) } }.buttonStyle(PillButtonStyle(height: 50))
                }
                Button("Switch computer", action: switchComputer).buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
            .padding(.horizontal, Metric.margin)
            .padding(.bottom, 8)
        }
    }
}

struct TooOldSample: View {
    let store: AppStore
    let computer: Bool

    var body: some View {
        var view = TooOldView(
            side: computer ? .computer(name: store.computer.name, version: "0.41.0") : .app,
            update: computer ? nil : { store.toast = "Sample data has no update" },
            retry: { store.toast = "Sample data has one version" },
            switchComputer: { store.path = [] }
        )
        if computer {
            view.features = [(.key, "The vault needs an update", "Update \(store.computer.name) to use it."), (.cloud, "Cloud sessions need an update", "Update \(store.computer.name) to use them.")]
        }
        return view.swipeToGoBack()
    }
}
