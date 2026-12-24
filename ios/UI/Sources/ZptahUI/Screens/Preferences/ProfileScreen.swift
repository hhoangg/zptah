import SwiftUI

/// S123 the profile, with the name sheet (S124) and the question before deleting the account (S130).
struct ProfileScreen: View {
    let store: AppStore

    private var account: AccountState { store.account }

    var body: some View {
        let profile = account.profile
        Page(title: "Profile") {
            if let problem = account.problem { AccountProblem(problem: problem) { Task { await load() } } }
            VStack(spacing: 0) {
                Button { account.sheet = .displayName } label: { ListRow(icon: .user, title: "Display name", value: profile?.displayName) }
                    .buttonStyle(RowButtonStyle())
                    .disabled(profile == nil)
                RowDivider()
                ListRow(icon: .account, title: "Handle", value: profile?.handle, trailing: .none)
            }
            .modifier(Grouped())
            FootNote("Your handle identifies you to the people you invite. It cannot be changed.").padding(.top, 10)
            VStack(spacing: 0) {
                Button { store.path.append(.preferences(.invites)) } label: {
                    ListRow(icon: .userAdd, title: "Invites", value: profile.map { "\($0.invitesLeft) left" })
                }
                .buttonStyle(RowButtonStyle())
                RowDivider()
                Button { store.path.append(.preferences(.security)) } label: {
                    ListRow(icon: .shield, title: "Security", value: account.passkeys.map { $0.count == 1 ? "1 passkey" : "\($0.count) passkeys" })
                }
                .buttonStyle(RowButtonStyle())
            }
            .modifier(Grouped())
            .padding(.top, 18)
            Button { account.sheet = .signOut } label: { ListRow(icon: .logout, title: "Sign out", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                .buttonStyle(RowButtonStyle())
                .modifier(Grouped())
                .padding(.top, 18)
            if store.preferencesBackend?.canDeleteAccount == true {
                Button { account.sheet = .deleteAccount } label: { ListRow(icon: .trash, title: "Delete account", iconColor: Tone.danger, titleColor: Tone.danger, trailing: .none) }
                    .buttonStyle(RowButtonStyle())
                    .modifier(Grouped())
                    .padding(.top, 18)
            }
            FootNote("Signing out also stops notifications and removes saved data on this phone.").padding(.top, 10)
        }
        .task { await load() }
    }

    private func load() async {
        await store.accountRead { backend in
            account.profile = try await backend.profile()
            account.passkeys = try await backend.passkeys()
        }
    }
}

/// Why the account could not be read or changed, with another try.
struct AccountProblem: View {
    let problem: String
    var retry: (() -> Void)?

    var body: some View {
        Button { retry?() } label: {
            Banner(icon: .warning, title: "That did not work", subtitle: problem, style: .danger, action: retry == nil ? nil : "Retry")
        }
        .buttonStyle(PressableStyle())
        .padding(.bottom, 14)
    }
}
