import SwiftUI

/// S84 passkeys, recovery codes and signed-in browsers.
struct SecurityScreen: View {
    let store: AppStore

    private var account: AccountState { store.account }
    private var canUsePasskey: Bool { store.preferencesBackend?.canUsePasskeyForAccount == true }

    var body: some View {
        let now = store.clock()
        Page(title: "Security", subtitle: "Your account") {
            if let problem = account.problem { AccountProblem(problem: problem) { Task { await load() } } }
            if let passkeys = account.passkeys {
                SectionLabel(title: "Passkeys", link: canUsePasskey ? "Add" : nil) { store.accountChange("Passkey added") { try await $0.addPasskey(); account.passkeys = try await $0.passkeys() } }
                RowGroup(passkeys) { passkey in
                    Button { store.path.append(.preferences(.passkey(id: passkey.id))) } label: {
                        ListRow(icon: .fingerprint, title: passkey.name, subtitle: Self.line(passkey, now: now), trailing: .none)
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
            if canUsePasskey {
                SectionLabel(title: "Recovery codes").padding(.top, 18)
                Button { account.sheet = .replaceCodes } label: { ListRow(icon: .key, title: "Make new codes", subtitle: "10 one-time codes, old ones stop") }
                    .buttonStyle(RowButtonStyle())
                    .modifier(Grouped())
            }
            if let clients = account.clients {
                SectionLabel(title: "Signed-in browsers").padding(.top, 18)
                RowGroup(clients) { client in
                    Button { account.sheet = client.current ? .thisPhone : .signOutClient(client) } label: {
                        ListRow(icon: client.isPhone ? .phone : .laptop, title: client.name, subtitle: client.current ? "Active now" : "Active \(Self.ago(client.lastSeenAt, now: now))",
                                value: client.current ? nil : "Sign out", valueColor: Tone.accent, pill: client.current ? (text: "This device", style: .info) : nil)
                    }
                    .buttonStyle(RowButtonStyle())
                }
                VStack(spacing: 0) {
                    if clients.contains(where: { !$0.current }) {
                        Button { account.sheet = .signOutOthers } label: { ListRow(icon: .logout, title: "Sign out everywhere else", trailing: .none) }
                            .buttonStyle(RowButtonStyle())
                        RowDivider()
                    }
                    Button { account.sheet = .signOut } label: { ListRow(icon: .logout, title: "Sign out", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                        .buttonStyle(RowButtonStyle())
                }
                .modifier(Grouped())
                .padding(.top, 18)
            }
        }
        .task { await load() }
    }

    private func load() async {
        await store.accountRead { backend in
            account.passkeys = try await backend.passkeys()
            account.clients = try await backend.signedInClients()
        }
    }

    static func line(_ passkey: PasskeyInfo, now: Date) -> String {
        let added = "Added \(Self.date(passkey.createdAt))"
        guard let used = passkey.lastUsedAt else { return "\(added) · never used" }
        return "\(added) · used \(day(used, now: now).lowercased())"
    }

    static func date(_ date: Date) -> String { date.formatted(.dateTime.month(.abbreviated).day().locale(Locale(identifier: "en_US"))) }

    static func day(_ date: Date, now: Date) -> String {
        let calendar = Calendar.current
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 0
        return days <= 0 ? "Today" : days == 1 ? "Yesterday" : Self.date(date)
    }

    static func ago(_ date: Date, now: Date) -> String {
        let minutes = max(0, Int(now.timeIntervalSince(date) / 60))
        if minutes < 1 { return "just now" }
        if minutes < 60 { return minutes == 1 ? "1 minute ago" : "\(minutes) minutes ago" }
        let hours = minutes / 60
        if hours < 24 { return hours == 1 ? "1 hour ago" : "\(hours) hours ago" }
        return "on \(Self.date(date))"
    }
}

/// S127 one passkey. Removing it (S128) needs a passkey check.
struct PasskeyScreen: View {
    let store: AppStore
    let id: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let account = store.account
        let passkey = account.passkeys?.first { $0.id == id }
        let now = store.clock()
        let only = account.passkeys?.count == 1
        Page(title: passkey?.name ?? "Passkey", subtitle: "Passkey") {
            if let problem = account.problem { AccountProblem(problem: problem) }
            if let passkey {
                VStack(spacing: 0) {
                    Button { account.sheet = .passkeyName(passkey) } label: { ListRow(icon: .edit, title: "Name", value: passkey.name) }
                        .buttonStyle(RowButtonStyle())
                    RowDivider()
                    ListRow(icon: .calendar, title: "Added", value: SecurityScreen.date(passkey.createdAt), trailing: .none)
                    RowDivider()
                    ListRow(icon: .clock, title: "Last used", value: passkey.lastUsedAt.map { SecurityScreen.day($0, now: now) } ?? "Never", trailing: .none)
                    RowDivider()
                    ListRow(icon: .cloud, title: "Backed up", value: passkey.backedUp ? "Yes" : "No", trailing: .none)
                }
                .modifier(Grouped())
                if store.preferencesBackend?.canUsePasskeyForAccount == true {
                    Button { account.sheet = .removePasskey(passkey) } label: { ListRow(icon: .trash, title: "Remove passkey", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                        .buttonStyle(RowButtonStyle())
                        .modifier(Grouped())
                        .padding(.top, 18)
                        .disabled(only)
                        .opacity(only ? 0.4 : 1)
                    if only || store.showsStateGallery {
                        if store.showsStateGallery { SectionLabel(title: "When it is your only passkey").padding(.top, 18) }
                        Banner(icon: .keyhole, title: "You need at least one passkey", subtitle: "Add another one before you remove it.", style: .warning)
                            .padding(.top, store.showsStateGallery ? 0 : 12)
                    }
                }
            }
        }
        .onChange(of: passkey == nil) { _, gone in if gone, account.passkeys != nil { dismiss() } }
    }
}
