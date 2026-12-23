import SwiftUI

@main
struct ZptahApp: App {
    @StateObject private var model = AppModel()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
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
        if model.signedIn {
            DesktopsView()
        } else {
            SignInView()
        }
    }
}

struct SignInView: View {
    @EnvironmentObject var model: AppModel
    @State private var showSettings = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 20) {
                Spacer()
                Image(systemName: "desktopcomputer").font(.system(size: 56)).foregroundStyle(.secondary)
                Text("zptah").font(.largeTitle.bold())
                Text("Sign in with the passkey of your zptah account at \(URL(string: model.prefs.baseURL)?.host ?? model.prefs.baseURL).")
                    .multilineTextAlignment(.center).foregroundStyle(.secondary).padding(.horizontal)
                Button {
                    Task { await model.signIn() }
                } label: {
                    Label(model.busy ? "Signing in…" : "Sign in with passkey", systemImage: "person.badge.key")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent).controlSize(.large).disabled(model.busy).padding(.horizontal, 32)
                if let error = model.error { Text(error).font(.footnote).foregroundStyle(.red).multilineTextAlignment(.center).padding(.horizontal) }
                Spacer()
            }
            .toolbar { Button { showSettings = true } label: { Image(systemName: "gearshape") } }
            .sheet(isPresented: $showSettings) { SettingsView() }
        }
    }
}

struct DesktopsView: View {
    @EnvironmentObject var model: AppModel
    @State private var showSettings = false

    var body: some View {
        NavigationStack {
            List {
                if let error = model.error { Text(error).foregroundStyle(.red) }
                Section("Desktops") {
                    ForEach(model.desktops) { desktop in
                        NavigationLink(value: desktop) {
                            HStack {
                                Circle().fill(desktop.online ? .green : .gray).frame(width: 8, height: 8)
                                VStack(alignment: .leading) {
                                    Text(desktop.name)
                                    if let os = desktop.os { Text(os).font(.caption).foregroundStyle(.secondary) }
                                }
                            }
                        }
                    }
                    if model.desktops.isEmpty { Text("No desktop yet. Pair one from zptah on your computer.").foregroundStyle(.secondary) }
                }
            }
            .navigationTitle("zptah")
            .navigationDestination(for: Desktop.self) { DesktopView(desktop: $0) }
            .refreshable { await model.loadDesktops() }
            .task { await model.loadDesktops(); _ = await model.notifications.requestPermission() }
            .toolbar { Button { showSettings = true } label: { Image(systemName: "gearshape") } }
            .sheet(isPresented: $showSettings) { SettingsView() }
        }
    }
}

struct DesktopView: View {
    @EnvironmentObject var model: AppModel
    let desktop: Desktop
    @State private var tab = 0
    @State private var route: ChatTarget?

    var body: some View {
        VStack(spacing: 0) {
            StatusBanner()
            Picker("", selection: $tab) {
                Text("Monos").tag(0)
                Text("Sessions").tag(1)
            }
            .pickerStyle(.segmented).padding()
            List {
                if tab == 0 {
                    ForEach(model.monos) { mono in
                        Button { route = ChatTarget(kind: "mono", id: mono.id, title: mono.name) } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(mono.name).foregroundStyle(.primary)
                                if let last = mono.lastMessage { Text(last).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
                            }
                        }
                    }
                } else {
                    ForEach(model.sessions.filter { $0.monoId == nil }) { session in
                        Button { route = ChatTarget(kind: "session", id: session.id, title: session.title) } label: {
                            HStack {
                                Text(session.title).foregroundStyle(.primary).lineLimit(1)
                                Spacer()
                                if let waiting = session.waiting { Text(waiting == "approval" ? "Needs approval" : "Question").font(.caption).foregroundStyle(.orange) }
                                else if session.busy { ProgressView().controlSize(.small) }
                            }
                        }
                    }
                }
            }
            .refreshable { await model.refreshWorkspace() }
        }
        .navigationTitle(desktop.name)
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(isPresented: Binding(get: { route != nil }, set: { if !$0 { route = nil } })) {
            if let route { ChatView(model: ChatModel(target: route, app: model)) }
        }
        .task { if model.currentDesktop?.id != desktop.id { await model.open(desktop) } }
        .onChange(of: model.pendingRoute) { pending in
            if let pending { route = pending; model.pendingRoute = nil }
        }
    }
}

struct StatusBanner: View {
    @EnvironmentObject var model: AppModel

    var body: some View {
        if !model.confirmed || !model.desktopOnline {
            VStack(alignment: .leading, spacing: 4) {
                Text(model.desktopOnline ? model.linkStatus.label : "Desktop offline").font(.subheadline.weight(.semibold))
                if case .pending = model.linkStatus, let fp = model.deviceFingerprint {
                    Text("On your desktop, confirm the device whose fingerprint starts with \(String(fp.prefix(8)).uppercased()).").font(.caption)
                }
                if case .needsLogin = model.linkStatus {
                    Button("Sign in") { Task { await model.signIn() } }.font(.caption)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(10)
            .background(Color.orange.opacity(0.15))
        }
    }
}

struct ChatView: View {
    @EnvironmentObject var app: AppModel
    @StateObject var model: ChatModel
    @State private var draft = ""

    init(model: ChatModel) { _model = StateObject(wrappedValue: model) }

    var body: some View {
        VStack(spacing: 0) {
            StatusBanner()
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 10) {
                        ForEach(model.turns) { turn in
                            ForEach(turn.items) { item in ItemView(item: item) }
                        }
                        ForEach(model.approvals) { approval in ApprovalCard(approval: approval, canAnswer: app.canControl) { allow in Task { await model.answer(approval, allow: allow) } } }
                        if let question = model.question { QuestionCard(question: question, canAnswer: app.canControl, model: model) }
                        Color.clear.frame(height: 1).id("bottom")
                    }
                    .padding()
                }
                .onChange(of: model.turns.count) { _ in withAnimation { proxy.scrollTo("bottom") } }
            }
            if let error = model.error { Text(error).font(.caption).foregroundStyle(.red).padding(.horizontal) }
            HStack(alignment: .bottom) {
                TextField("Message", text: $draft, axis: .vertical).lineLimit(1...6).textFieldStyle(.roundedBorder)
                if model.busy {
                    Button { Task { await model.cancel() } } label: { Image(systemName: "stop.circle.fill").font(.title2) }.disabled(!app.canControl)
                }
                Button {
                    let text = draft
                    Task { if await model.send(text) { draft = "" } }
                } label: { Image(systemName: "arrow.up.circle.fill").font(.title2) }
                .disabled(draft.trimmingCharacters(in: .whitespaces).isEmpty || model.sending || !app.canControl)
            }
            .padding()
        }
        .navigationTitle(model.target.title)
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { model.start(); app.setVisible(model.target) }
        .onDisappear { model.stop(); app.setVisible(nil) }
    }
}

struct ItemView: View {
    let item: TurnItem

    var body: some View {
        switch item.type {
        case "user":
            Text(item.text ?? "").padding(10).background(Color.accentColor.opacity(0.15)).clipShape(RoundedRectangle(cornerRadius: 12)).frame(maxWidth: .infinity, alignment: .trailing)
        case "text":
            Text((try? AttributedString(markdown: item.text ?? "", options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(item.text ?? "")).textSelection(.enabled)
        case "work":
            Label("Working…", systemImage: "gearshape.2").font(.caption).foregroundStyle(.secondary)
        default:
            if let text = item.text { Text(text).font(.footnote).foregroundStyle(.secondary) }
        }
    }
}

struct ApprovalCard: View {
    let approval: Approval
    let canAnswer: Bool
    let onAnswer: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(approval.label).font(.headline)
            Text(approval.detail).font(.system(.footnote, design: .monospaced))
            HStack {
                if approval.canAllow { Button("Allow once") { onAnswer(true) }.buttonStyle(.borderedProminent) }
                Button("Deny", role: .destructive) { onAnswer(false) }.buttonStyle(.bordered)
            }
            .disabled(!canAnswer)
            if !approval.canAllow { Text("Allow this one on the desktop.").font(.caption).foregroundStyle(.secondary) }
        }
        .padding().background(Color.yellow.opacity(0.15)).clipShape(RoundedRectangle(cornerRadius: 12))
    }
}

struct QuestionCard: View {
    let question: QuestionPrompt
    let canAnswer: Bool
    @ObservedObject var model: ChatModel
    @State private var choices: [String: Set<String>] = [:]
    @State private var custom: [String: String] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let title = question.title { Text(title).font(.headline) }
            ForEach(question.questions) { q in
                VStack(alignment: .leading, spacing: 6) {
                    if let header = q.header { Text(header).font(.caption).foregroundStyle(.secondary) }
                    Text(q.prompt)
                    ForEach(q.options, id: \.id) { option in
                        let selected = choices[q.id, default: []].contains(option.id)
                        Button {
                            var set = q.multiSelect ? choices[q.id, default: []] : []
                            if selected { set.remove(option.id) } else { set.insert(option.id) }
                            choices[q.id] = set
                        } label: { Label(option.label, systemImage: selected ? "checkmark.circle.fill" : "circle") }
                    }
                    if q.allowCustom { TextField("Your own answer", text: Binding(get: { custom[q.id] ?? "" }, set: { custom[q.id] = $0 })).textFieldStyle(.roundedBorder) }
                }
            }
            HStack {
                Button("Answer") {
                    Task { await model.answer(question: question, choices: choices.mapValues { Array($0) }, custom: custom) }
                }.buttonStyle(.borderedProminent)
                Button("Skip") { Task { await model.skip(question: question) } }.buttonStyle(.bordered)
            }
            .disabled(!canAnswer)
        }
        .padding().background(Color.blue.opacity(0.1)).clipShape(RoundedRectangle(cornerRadius: 12))
    }
}

struct SettingsView: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var server = ""
    @State private var serverError: String?
    @State private var confirmForget = false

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
                    Toggle("Notify when a turn finishes", isOn: Binding(get: { model.prefs.notifyFinished }, set: { model.objectWillChange.send(); model.prefs.notifyFinished = $0 }))
                } header: { Text("Notifications") } footer: {
                    Text("Without Apple push (it needs a paid developer account), alerts only arrive while the app runs. \"Keep running in background\" asks for location access only so iOS keeps the app and its connection alive. The location is never read, stored or sent. It costs noticeable battery (roughly like a navigation app in the background) and shows the location indicator. Off by default.")
                }

                Section("This device") {
                    if let fp = model.deviceFingerprint { LabeledContent("Fingerprint", value: String(fp.prefix(16)).uppercased()) }
                    if let id = model.prefs.deviceId { LabeledContent("Device id", value: String(id.prefix(8))) }
                    if model.signedIn { Button("Sign out", role: .destructive) { Task { await model.signOut(); dismiss() } } }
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
            .alert("Forget this phone?", isPresented: $confirmForget) {
                Button("Forget this phone", role: .destructive) { Task { await model.forgetPhone(); dismiss() } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("It gets a new key and forgets the keys of all your computers, so it can no longer notice that one of them changed. Each computer has to confirm it again: compare the fingerprint on its screen first.")
            }
        }
    }
}
