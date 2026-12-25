import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// The sheets of the account and phone pages. Each question says what is lost before anything happens.
struct AccountSheetView: View {
    let store: AppStore
    let sheet: PreferencesSheet
    @State private var name = ""

    private var account: AccountState { store.account }
    private func close() { account.sheet = nil }

    static func height(_ sheet: PreferencesSheet) -> CGFloat {
        switch sheet {
        case .displayName, .passkeyName: 660
        case .newInvite: 540
        case .removePasskey, .replaceCodes, .signOutClient, .signOutOthers, .revokeInvite: 430
        case .signOut: 440
        case .thisPhone: 470
        case .forgetPhone: 520
        case .deleteAccount: 620
        }
    }

    var body: some View {
        switch sheet {
        case .displayName:
            nameSheet("Display name", current: account.profile?.displayName, hint: "Shown to the people you invite. 64 characters at most.") { name, backend in
                try await backend.setDisplayName(name)
                account.profile = try await backend.profile()
            }
        case .passkeyName(let passkey):
            nameSheet("Name", current: passkey.name, hint: "64 characters at most.") { name, backend in
                try await backend.renamePasskey(passkey.id, to: name)
                account.passkeys = try await backend.passkeys()
            }
        case .removePasskey(let passkey):
            question(.fingerprint, Tone.danger, Tone.dangerFill, "Remove this passkey?", "\(passkey.name) can no longer sign in to your account.") {
                button("Remove with passkey", .destructive, icon: .fingerprint) {
                    store.accountChange("Passkey removed") { try await $0.removePasskey(passkey.id); account.passkeys = try await $0.passkeys() }
                }
                button("Keep it", .secondary, action: close)
            }
        case .replaceCodes:
            question(.key, Tone.warning, Tone.warningFill, "Replace your recovery codes?", "Your current codes stop working as soon as the new ones are created.") {
                button("Replace with passkey", .primary, icon: .fingerprint) { store.accountChange { try await $0.replaceRecoveryCodes() } }
                button("Cancel", .secondary, action: close)
            }
        case .signOut:
            question(.logout, Tone.danger, Tone.dangerFill, "Sign out?", "This phone stops getting alerts and removes the saved data of your account, your marks and chat photos included. Your computers keep their files and chats.") {
                button("Sign out", .destructive) { leave { await $0.signOut() } }
                button("Stay signed in", .secondary, action: close)
            }
        case .signOutClient(let client):
            question(.logout, Tone.warning, Tone.warningFill, "Sign out \(client.name)?", "It has to sign in again with a passkey. Nothing on your computers is removed.") {
                button("Sign it out", .destructive) {
                    store.accountChange("Signed out") { try await $0.signOut(client: client.id); account.clients = try await $0.signedInClients() }
                }
                button("Cancel", .secondary, action: close)
            }
        case .signOutOthers:
            question(.logout, Tone.warning, Tone.warningFill, "Sign out everywhere else?", "Every other browser and app has to sign in again with a passkey. This phone stays signed in.") {
                button("Sign them out", .destructive) {
                    store.accountChange("Signed out everywhere else") { try await store.signOutOthers($0) }
                }
                button("Cancel", .secondary, action: close)
            }
        case .thisPhone:
            let fingerprint = store.preferencesBackend?.phoneFingerprint.map { "Its key starts \($0.prefix(16).uppercased())." } ?? "It has no key yet."
            question(.phone, Tone.accent, Tone.accentFill, "This phone", fingerprint) {
                button("Sign out", .secondary) { account.sheet = .signOut }
                button("Forget this phone", .destructive) { account.sheet = .forgetPhone }
                button("Close", .ghost, action: close)
            }
        case .forgetPhone:
            question(.phone, Tone.danger, Tone.dangerFill, "Forget this phone?", "You are signed out, and the phone gets a new key and forgets the keys of all your computers, so it can no longer notice that one of them changed. Each computer has to confirm it again: compare the fingerprint on its screen first.") {
                button("Forget this phone", .destructive) { leave { await $0.forgetPhone() } }
                button("Keep it", .secondary, action: close)
            }
        case .newInvite(let invite):
            inviteSheet(invite)
        case .revokeInvite(let invite):
            question(.cancelCircle, Tone.danger, Tone.dangerFill, "Revoke this invite?", "Its link stops working. Someone who already joined with it is not affected.") {
                button("Revoke invite", .destructive) {
                    store.accountChange("Invite revoked") { try await $0.revokeInvite(invite.id); account.invites = try await $0.invites() }
                }
                button("Keep it", .secondary, action: close)
            }
        case .deleteAccount:
            ConfirmSheet(icon: .trash, color: Tone.danger, fill: Tone.dangerFill, title: "Delete your account?", message: "This cannot be undone. Your computers keep their own files and chats.") {
                VStack(spacing: 0) {
                    ListRow(icon: .computer, title: "Every computer is unpaired", trailing: .none)
                    RowDivider()
                    ListRow(icon: .phone, title: "Every device loses access", trailing: .none)
                    RowDivider()
                    ListRow(icon: .key, title: "Passkeys and codes stop working", trailing: .none)
                }
                .modifier(Grouped(fill: Tone.raised))
                .padding(.top, 20)
            } buttons: {
                button("Delete with passkey", .destructive, icon: .fingerprint) { store.accountChange { try await $0.deleteAccount(); await $0.signOut() } }
                button("Keep my account", .secondary, action: close)
            }
        }
    }

    /// Closes the sheet, then does what takes this phone out of the account.
    private func leave(_ action: @escaping (any PreferencesBackend) async -> Void) {
        guard let backend = store.preferencesBackend, !account.busy else { return }
        account.busy = true
        close()
        Task {
            await action(backend)
            account.busy = false
        }
    }

    private func question<Buttons: View>(_ icon: IconName, _ color: Color, _ fill: Color, _ title: String, _ message: String, @ViewBuilder buttons: () -> Buttons) -> some View {
        ConfirmSheet(icon: icon, color: color, fill: fill, title: title, message: message, extra: { EmptyView() }, buttons: buttons)
    }

    private func button(_ label: String, _ variant: PillButtonStyle.Variant, icon: IconName? = nil, action: @escaping () -> Void) -> some View {
        WideButton(label: label, icon: icon, variant: variant, disabled: account.busy, action: action)
    }

    private func nameSheet(_ title: String, current: String?, hint: String, save: @escaping (String, any PreferencesBackend) async throws -> Void) -> some View {
        let valid = AccountProfile.name(name)
        return SheetScaffold(title: title, done: account.busy ? "Saving…" : "Save", canDone: valid != nil && !account.busy, cancel: ("Cancel", close), onDone: {
            guard let valid else { return }
            if valid == current { return close() }
            store.accountChange("Saved") { try await save(valid, $0) }
        }) {
            LabeledField(label: title, text: $name, hint: account.problem ?? hint, autofocus: true)
        }
        .onAppear { name = current ?? ""; account.problem = nil }
    }

    private func inviteSheet(_ invite: NewInvite) -> some View {
        ConfirmSheet(icon: .userAdd, color: Tone.accent, fill: Tone.accentFill, title: "Your new invite", message: "Copy this link now and send it. zptah cannot show it again.") {
            ListRow(icon: .link, title: invite.address, subtitle: "Invite \(invite.code)", trailing: .none)
                .modifier(Grouped(fill: Tone.raised))
                .padding(.top, 20)
        } buttons: {
            ShareLink(item: invite.link) { HStack(spacing: 8) { Icon(.share, size: 18); Text("Share link") } }
                .buttonStyle(PillButtonStyle(height: 50))
            WideButton(label: "Copy link", icon: .copy, variant: .secondary) {
                // This phone only, and the pasteboard forgets it after ten minutes: the code works for whoever has it.
                UIPasteboard.general.setItems([[UTType.plainText.identifier: invite.link]], options: [.localOnly: true, .expirationDate: Date().addingTimeInterval(600)])
                close()
                store.succeeded = "Link copied"
                store.toast = "Link copied"
            }
            WideButton(label: "Done", variant: .ghost, action: close)
        }
        // The link opens an account for whoever has it: not in the app switcher's picture.
        .coversWhenInactive { true }
    }
}

extension AppStore {
    /// "Everywhere else" is the list as it is now, not as the page read it: each one is tried, then it is read again
    /// and what is left is said.
    func signOutOthers(_ backend: any PreferencesBackend) async throws {
        for client in try await backend.signedInClients() where !client.current {
            // One that did not work shows in the list that is read next.
            try? await backend.signOut(client: client.id)
        }
        account.clients = try await backend.signedInClients()
        let left = account.clients?.filter { !$0.current }.count ?? 0
        if left > 0 { throw BackendError(left == 1 ? "1 other sign-in is still there. Try again." : "\(left) other sign-ins are still there. Try again.") }
    }
}
