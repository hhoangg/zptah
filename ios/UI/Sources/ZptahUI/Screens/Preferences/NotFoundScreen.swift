import SwiftUI

/// S228: a link this app cannot open. "Try again" shows only where there is something to try again.
struct NotFoundScreen: View {
    let store: AppStore

    var body: some View {
        VStack(spacing: 0) {
            PageHeader(title: "zptah")
            ScrollView {
                VStack(spacing: 0) {
                    EmptyState(icon: .warning, iconColor: Tone.warning, title: "Something went wrong",
                               message: "This page could not open.\nYour chats are safe on the computer.", spacing: 10)
                        .padding(.top, 68)
                    VStack(spacing: 10) {
                        if let retry = store.retryPage { WideButton(label: "Try again", icon: .refresh, action: retry) }
                        WideButton(label: "Go to Home", icon: .home, variant: .secondary) {
                            store.path = []
                            store.tab = .home
                        }
                        if store.computerSettingsBackend != nil {
                            WideButton(label: "Report a bug", variant: .ghost) { store.path = [.computerSettings(.bugReport)] }
                        }
                    }
                    .padding(.top, 24)
                }
                .padding(.horizontal, Metric.margin)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .background(Tone.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .swipeToGoBack()
    }
}
