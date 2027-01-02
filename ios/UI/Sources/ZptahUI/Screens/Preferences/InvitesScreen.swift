import SwiftUI

/// S125 the invites, with the new one (S126).
struct InvitesScreen: View {
    let store: AppStore

    private var account: AccountState { store.account }

    var body: some View {
        let list = account.invites
        let now = store.clock()
        let none = list?.remaining == 0
        let paused = account.invitesPaused
        Page(
            title: "Invites",
            subtitle: list.map { "\($0.remaining) of \($0.granted) left" },
            action: list != nil && !none ? (icon: .add, label: "Create invite", run: create) : nil
        ) {
            if let problem = account.problem { AccountProblem(problem: problem) { Task { await load() } } }
            if let list {
                if list.invites.isEmpty {
                    EmptyState(icon: .userAdd, title: "No invites yet", message: "Create a link and send it to someone.").padding(.top, 40)
                } else {
                    RowGroup(list.invites) { row($0, now: now) }
                }
                FootNote("Each invite works once and expires after 7 days. Only people you invite can create an account.").padding(.top, 12)
                if store.showsStateGallery {
                    SectionLabel(title: "When you cannot invite").padding(.top, 20)
                }
                if paused || store.showsStateGallery {
                    Banner(icon: .pause, title: "Invites are paused", subtitle: "Try again later.", style: .warning)
                        .padding(.top, store.showsStateGallery ? 0 : 18)
                }
                if none || store.showsStateGallery {
                    Banner(icon: .mail, title: "You have no invites left", subtitle: "Ask who runs the server for more.", style: .warning)
                        .padding(.top, 12)
                }
            }
        } footer: {
            if list != nil, !none {
                Button(action: create) { Label { Text("Create invite") } icon: { Icon(.userAdd, size: 18) } }
                    .buttonStyle(PillButtonStyle(height: 50))
                    .disabled(account.busy)
                    .padding(.horizontal, Metric.margin)
                    .padding(.bottom, 10)
            }
        }
        .task { await load() }
    }

    @ViewBuilder private func row(_ invite: Invite, now: Date) -> some View {
        let created = "Created \(SecurityScreen.day(invite.createdAt, now: now) == "Today" ? "today" : SecurityScreen.date(invite.createdAt))"
        switch invite.state(now: now) {
        case .unused:
            Button { account.sheet = .revokeInvite(invite) } label: {
                ListRow(icon: .mail, title: "Unused invite", subtitle: "\(created), expires \(SecurityScreen.date(invite.expiresAt))", value: "Revoke", valueColor: Tone.danger, trailing: .none)
            }
            .buttonStyle(RowButtonStyle())
        case .joined:
            ListRow(icon: .success, title: "\(invite.usedBy ?? "Someone") joined", subtitle: "\(created), joined \(SecurityScreen.date(invite.usedAt ?? invite.createdAt))", iconColor: Tone.success, trailing: .none)
        case .expired:
            ListRow(icon: .hourglass, title: "Expired invite", subtitle: created, trailing: .none)
        case .revoked:
            ListRow(icon: .cancelCircle, title: "Revoked invite", subtitle: created, trailing: .none)
        }
    }

    private func load() async {
        await store.accountRead { account.invites = try await $0.invites() }
    }

    private func create() {
        store.accountCreateInvite()
    }
}

extension AppStore {
    /// One invite per tap: a second tap while the server answers does nothing.
    func accountCreateInvite() {
        guard !account.busy, let backend = preferencesBackend else { return }
        account.busy = true
        account.problem = nil
        Task {
            defer { account.busy = false }
            do {
                let invite = try await backend.createInvite()
                account.invitesPaused = false
                account.invites = try? await backend.invites()
                account.sheet = .newInvite(invite)
            } catch let error as InvitesPaused {
                account.invitesPaused = true
                toast = error.localizedDescription
            } catch {
                account.problem = error.localizedDescription
            }
        }
    }
}

/// The server takes no new invites for now.
public struct InvitesPaused: LocalizedError {
    public init() {}
    public var errorDescription: String? { "Invites are paused. Try again later." }
}
