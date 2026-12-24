import SwiftUI
import ZptahSampleData
import ZptahUI

/// The interface with invented data: no account, no network, no Rust core. A separate app with its own name and bundle
/// id, never part of the released one.
///
/// Launch arguments, for `ios/scripts/screenshots.sh`:
///   -screen home|sessions|inbox|settings|chat   what to open
///   -screen s05 … s187                          the state of one design screen
///   -scenario full|homeFrame|empty|loading|offline|readOnly
///   -hideSampleTag YES                          leaves out the "Sample data" tag, to compare with the design
///   -solidGlass YES                             the Reduce Transparency look
@main
struct SampleApp: App {
    @State private var backend = SampleApp.makeBackend()
    private let defaults = UserDefaults.standard
    @ObservedObject private var notifications = SampleNotifications.shared

    var body: some Scene {
        WindowGroup {
            Group {
                if let screen = defaults.string(forKey: "screen"), let page = SampleNotes.page(screen) {
                    page
                } else if let screen = defaults.string(forKey: "screen"), let standalone = SampleStandalone(screen: screen) {
                    standalone
                } else if let screen = defaults.string(forKey: "screen"), let share = SampleShareScreen(screen: screen) {
                    share
                } else if let screen = defaults.string(forKey: "screen"), let widgets = SampleWidgetScreen(screen: screen) {
                    widgets
                } else {
                    RootView(store: backend.store)
                }
            }
                .environment(\.solidGlass, defaults.bool(forKey: "solidGlass"))
                .task {
                    let screen = defaults.string(forKey: "screen") ?? ""
                    if SampleNotifications.screens.contains(screen) { await SampleNotifications.shared.start(screen) }
                }
                // For the UI tests: something stops the instances while the app is away.
                .onReceive(NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)) { _ in
                    if defaults.bool(forKey: "cloudStopsElsewhere") { backend.sampleCloudStoppedElsewhere = true }
                }
                .overlay(alignment: .top) {
                    if !defaults.bool(forKey: "hideSampleTag") { SampleTag() }
                }
                .overlay(alignment: .bottom) {
                    if let outcome = notifications.outcome { Text("Action: \(outcome)").font(.footnote).accessibilityIdentifier("action-outcome") }
                }
        }
    }

    @MainActor private static func makeBackend() -> SampleBackend {
        let arguments = UserDefaults.standard
        let screen = arguments.string(forKey: "screen") ?? "home"
        let backend = SampleBackend(
            SampleBackend.Scenario(rawValue: arguments.string(forKey: "scenario") ?? "") ?? .full,
            chatsOpenAtTop: screen == "chat"
        )
        let loading = arguments.double(forKey: "cloudLoadingSeconds")
        if loading > 0 { backend.sampleCloudLoadingUntil = Date().addingTimeInterval(loading) }
        backend.sampleStartLost = arguments.bool(forKey: "startLost")
        if arguments.bool(forKey: "cloudStopsElsewhere") { backend.sampleCloudHoldsStill() }
        if let tab = AppStore.Tab(rawValue: screen) { backend.store.tab = tab }
        if screen == "chat", let mono = backend.store.monos.first { backend.store.open(mono.chat) }
        backend.show(screen)
        return backend
    }
}

/// Always on screen, so a sample can never be taken for an account.
private struct SampleTag: View {
    var body: some View {
        Text("SAMPLE DATA")
            .font(.system(size: 10, weight: .bold))
            .foregroundStyle(.black)
            .padding(.horizontal, 8)
            .padding(.vertical, 2)
            .background(.yellow, in: Capsule())
            .padding(.top, 1)
            .allowsHitTesting(false)
    }
}

#Preview("Home") { RootView(store: SampleBackend().store) }
#Preview("Offline") { RootView(store: SampleBackend(.offline).store) }
#Preview("Empty") { RootView(store: SampleBackend(.empty).store) }
#Preview("Large text") { RootView(store: SampleBackend().store).dynamicTypeSize(.accessibility2) }
