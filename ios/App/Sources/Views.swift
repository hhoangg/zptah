import SwiftUI
import UIKit
import ZptahUI

/// Makes the model before any screen: a button of a notification starts the app in the background, where there is none.
final class AppDelegate: NSObject, UIApplicationDelegate, ObservableObject {
    private(set) lazy var model = MainActor.assumeIsolated { AppModel() }

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        _ = model
        return true
    }
}

@main
struct ZptahApp: App {
    @UIApplicationDelegateAdaptor private var delegate: AppDelegate
    private var model: AppModel { delegate.model }
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .task { await model.resumePending() }
                .onOpenURL { model.handle(url: $0) }
                .onChange(of: phase) { phase in
                    if phase == .active { model.foreground() }
                }
        }
    }
}

struct RootView: View {
    @EnvironmentObject var model: AppModel

    var body: some View {
        if !model.signedIn {
            SignInFlow()
        } else if model.needsCodes {
            RecoveryCodesFlow()
        } else if !model.prefs.onboarded {
            FirstRunFlow()
        } else {
            LinkedRoot { DesktopsView() }
        }
    }
}

struct DesktopsView: View {
    @EnvironmentObject var model: AppModel
    @State private var showSettings = false
    @State private var loaded = false

    var body: some View {
        NavigationStack {
            Group {
            if loaded, model.desktops.isEmpty, model.error == nil {
                NoComputersView { await model.loadDesktops() }
            } else {
            List {
                if let error = model.error { Text(error).foregroundStyle(.red) }
                Section("Desktops") {
                    ForEach(model.desktops) { desktop in
                        Button { model.switchTo(desktop) } label: {
                            HStack {
                                Circle().fill(desktop.online ? .green : .gray).frame(width: 8, height: 8)
                                VStack(alignment: .leading) {
                                    Text(desktop.name).foregroundStyle(.primary)
                                    if let os = desktop.os { Text(os).font(.caption).foregroundStyle(.secondary) }
                                }
                            }
                        }
                    }
                }
            }
            .refreshable { await model.loadDesktops() }
            .navigationTitle("zptah")
            }
            }
            .task {
                await model.loadDesktops()
                loaded = true
            }
            .toolbar { Button { showSettings = true } label: { Image(systemName: "gearshape") } }
            .sheet(isPresented: $showSettings) { SettingsView() }
        }
    }
}

struct SettingsView: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var server = ""
    @State private var serverError: String?
    @State private var confirmForget = false
    @State private var confirmSignOut = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("https://…", text: $server).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    if let serverError { Text(serverError).foregroundStyle(.red).font(.caption) }
                    Button("Save server") {
                        guard let url = Preferences.normalized(server) else { serverError = "Use an https:// address"; return }
                        // Sign out of the old server before switching, so its cookie never goes to the new one.
                        Task { await model.switchServer(to: url) }
                        serverError = nil
                    }
                } header: { Text("Server") } footer: { Text("The zptah web address you sign in to (your own Worker). Changing it signs you out.") }

                Section {
                    Toggle("Keep running in background", isOn: Binding(get: { model.prefs.keepAlive }, set: { model.setKeepAlive($0) }))
                } footer: {
                    Text("Asks for location access only so iOS keeps the app and its connection alive. The location is never read, stored or sent. It costs noticeable battery and shows the location indicator. Off by default. The choice of alerts is under Settings once a computer is connected.")
                }

                Section("This device") {
                    if let fp = model.deviceFingerprint { LabeledContent("Fingerprint", value: String(fp.prefix(16)).uppercased()) }
                    if let id = model.prefs.deviceId { LabeledContent("Device id", value: String(id.prefix(8))) }
                    if model.signedIn { Button("Sign out", role: .destructive) { confirmSignOut = true } }
                }

                Section {
                    Button("Forget this phone", role: .destructive) { confirmForget = true }
                } footer: {
                    Text("Needed when a computer's key changed because zptah was set up again on it. The phone signs out and starts as a new device.")
                }
            }
            .navigationTitle("Settings")
            .toolbar { Button("Done") { dismiss() } }
            .onAppear { server = model.prefs.baseURL }
            .alert("Sign out?", isPresented: $confirmSignOut) {
                Button("Sign out", role: .destructive) { Task { await model.signOut(); dismiss() } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("This phone stops getting alerts and removes the saved data of your account. Your computers keep their files and chats.")
            }
            .alert("Forget this phone?", isPresented: $confirmForget) {
                Button("Forget this phone", role: .destructive) { Task { await model.forgetPhone(); dismiss() } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("It gets a new key and forgets the keys of all your computers, so it can no longer notice that one of them changed. Each computer has to confirm it again: compare the fingerprint on its screen first.")
            }
        }
    }
}
