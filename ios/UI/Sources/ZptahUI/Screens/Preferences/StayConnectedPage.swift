import SwiftUI

/// "Stay connected" in Settings: the switch of what S17 asks at first run, with the same words about its cost.
struct StayConnectedPage: View {
    let store: AppStore
    @State private var on = false

    var body: some View {
        Page(title: "Stay connected", subtitle: "Only on this phone") {
            SwitchRow(icon: .location, title: "Keep running in background", subtitle: "Alerts arrive while the app is closed", isOn: Binding(
                get: { on },
                set: { value in
                    on = value
                    store.preferencesBackend?.setStaysConnected(value)
                    store.settings.staysConnected = value
                }
            ))
            .modifier(Grouped())
            RowGroup([0, 1, 2], id: \.self) { row in
                switch row {
                case 0: ListRow(icon: .keyhole, title: "Your location is never read", subtitle: "Not stored and not sent anywhere", trailing: .none)
                case 1: ListRow(icon: .bolt, title: "Uses noticeable battery", subtitle: "About as much as a navigation app", trailing: .none)
                default: ListRow(icon: .info, title: "Shows the location indicator", subtitle: "While the app runs in the background", trailing: .none)
                }
            }
            .padding(.top, 18)
            FootNote("Optional. iOS pauses apps you are not using. Location access keeps the link to your computer open. Without it alerts only arrive while the app is open.")
                .padding(.top, 14)
        }
        .onAppear { on = store.preferencesBackend?.staysConnected == true }
    }
}
