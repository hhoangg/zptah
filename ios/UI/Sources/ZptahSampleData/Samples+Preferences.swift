import Foundation
import UIKit
import ZptahUI

/// An invented account. Nothing in it belongs to anyone.
extension Samples {
    static func day(_ month: Int, _ day: Int, year: Int = 2026) -> Date {
        Calendar.current.date(from: DateComponents(year: year, month: month, day: day, hour: 9))!
    }

    static let profile = AccountProfile(displayName: "Sam Demo", handle: "sam-demo", invitesLeft: 2)

    static let passkeys = [
        PasskeyInfo(id: "sample-phone", name: "This phone", createdAt: day(12, 2), lastUsedAt: ago(minutes: 1), backedUp: true),
        PasskeyInfo(id: "sample-laptop", name: "Work laptop", createdAt: day(11, 18), lastUsedAt: day(12, 22), backedUp: true),
    ]

    static let clients = [
        SignedInClient(id: "sample-this", name: "This phone", isPhone: true, lastSeenAt: ago(minutes: 0), current: true),
        SignedInClient(id: "sample-browser", name: "Laptop browser", isPhone: false, lastSeenAt: ago(minutes: 120), current: false),
    ]

    static let invites = InviteList(invites: [
        Invite(id: "sample-unused", createdAt: day(12, 21), expiresAt: day(12, 28)),
        Invite(id: "sample-joined", createdAt: day(12, 2), expiresAt: day(12, 9), usedAt: day(12, 3), usedBy: "Robin Demo"),
        Invite(id: "sample-expired", createdAt: day(11, 20), expiresAt: day(11, 27)),
        Invite(id: "sample-revoked", createdAt: day(11, 12), expiresAt: day(11, 19), revokedAt: day(11, 13)),
    ], granted: 5, remaining: 2)

    static let newInvite = NewInvite(address: "zptah.example/register", code: "DEMO-0000")

    static let alerts = AlertSettings(
        permission: .allowed, on: true, paused: false,
        groups: [
            .init(id: "studio", title: "From Studio Mac", asks: true, finished: true, monos: true),
            .init(id: "build", title: "From build-box", asks: true, finished: false),
        ],
        messageContent: "Shown", hasWidgets: true
    )

    /// A drawn pattern that stands for a photo of the user's.
    @MainActor static var dots: Data {
        let size = CGSize(width: 361, height: 280)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        return UIGraphicsImageRenderer(size: size, format: format).pngData { context in
            UIColor(white: 0.45, alpha: 1).setFill()
            for column in 0..<19 {
                for row in 0..<14 {
                    let dot = 2 + 4.9 * abs(sin(.pi * Double(column) / 9)) * abs(cos(.pi * Double(row) / 8))
                    context.cgContext.fillEllipse(in: CGRect(x: 14 + 19 * Double(column), y: 14 + 20 * Double(row), width: dot, height: dot))
                }
            }
        }
    }
}

extension SampleBackend: PreferencesBackend {
    public var canUsePasskeyForAccount: Bool { true }
    public var canDeleteAccount: Bool { true }
    public var phoneFingerprint: String? { "0000111122223333" }

    public func profile() async throws -> AccountProfile { sampleProfile }
    public func setDisplayName(_ name: String) async throws {
        if sampleUnreachable { throw BackendError("The server could not be reached.") }
        sampleProfile.displayName = name
    }
    public func passkeys() async throws -> [PasskeyInfo] { samplePasskeys }
    public func addPasskey() async throws { store.toast = "Sample data adds no passkey" }
    public func renamePasskey(_ id: String, to name: String) async throws {
        if let at = samplePasskeys.firstIndex(where: { $0.id == id }) { samplePasskeys[at].name = name }
    }
    public func removePasskey(_ id: String) async throws { samplePasskeys.removeAll { $0.id == id } }
    public func replaceRecoveryCodes() async throws {}
    public func signedInClients() async throws -> [SignedInClient] { sampleClients }
    public func signOut(client id: String) async throws {
        if sampleStuckClients.contains(id) { throw BackendError("The server could not be reached.") }
        sampleClients.removeAll { $0.id == id }
    }
    public func invites() async throws -> InviteList { sampleInvites }

    public func createInvite() async throws -> NewInvite {
        sampleInvites.invites.insert(Invite(id: "sample-new-\(sampleInvites.invites.count)", createdAt: Self.now, expiresAt: Self.now.addingTimeInterval(7 * 86_400)), at: 0)
        sampleInvites.remaining = max(0, sampleInvites.remaining - 1)
        return Samples.newInvite
    }

    public func revokeInvite(_ id: String) async throws {
        if let at = sampleInvites.invites.firstIndex(where: { $0.id == id }) { sampleInvites.invites[at].revokedAt = Self.now }
    }

    public func deleteAccount() async throws {}
    public func signOut() async { store.toast = "Sample data has no account" }
    public func forgetPhone() async { store.toast = "Sample data forgets nothing" }

    public func alertSettings() async -> AlertSettings { sampleAlerts }
    public func setAlerts(_ settings: AlertSettings) async -> AlertSettings {
        sampleAlerts = settings
        return settings
    }
    public func openSystemSettings() { store.toast = "Sample data opens no settings" }
    public func sendTestAlert() async -> TestAlertResult { sampleAlerts.allows ? .sent : .off }
    public var staysConnected: Bool { sampleStays }
    public func setStaysConnected(_ on: Bool) { sampleStays = on }

    /// The states of part 4.8, by design screen.
    func showPreferences(_ screen: String) -> Bool {
        let account = store.account
        func page(_ routes: PreferencesRoute...) {
            store.tab = .settings
            store.path = routes.map { .preferences($0) }
        }
        // What a page reads is there before it asks, so the first picture is complete.
        account.profile = sampleProfile
        account.passkeys = samplePasskeys
        account.clients = sampleClients
        account.invites = sampleInvites
        account.alerts = sampleAlerts

        switch screen {
        case "s77": page(.notifications)
        case "s288": page(.widgets)
        case "s214":
            sampleAlerts.permission = .denied
            account.alerts = sampleAlerts
            store.showsStateGallery = true
            page(.notifications)
        case "s215":
            sampleAlerts.paused = true
            account.alerts = sampleAlerts
            store.showsStateGallery = true
            page(.notifications)
        case "s216":
            account.testResult = .sent
            store.showsStateGallery = true
            page(.notifications)
        case "s83": page(.appearance)
        case "s218":
            ChatBackgrounds.shared.set(Samples.dots, for: "storefront")
            store.showsStateGallery = true
            page(.appearance, .chatBackground(project: "storefront"))
        case "s84": page(.security)
        case "s127":
            store.showsStateGallery = true
            page(.security, .passkey(id: "sample-laptop"))
        case "s128":
            page(.security, .passkey(id: "sample-laptop"))
            account.sheet = .removePasskey(samplePasskeys[1])
        case "s129":
            page(.security)
            account.sheet = .replaceCodes
        case "s123": page(.profile)
        case "s124":
            page(.profile)
            account.sheet = .displayName
        case "s130":
            page(.profile)
            account.sheet = .deleteAccount
        case "s125":
            store.showsStateGallery = true
            page(.invites)
        case "s126":
            sampleInvites = InviteList(invites: [Invite(id: "sample-new", createdAt: Self.now, expiresAt: Self.now.addingTimeInterval(7 * 86_400))], granted: 5, remaining: 1)
            account.invites = sampleInvites
            page(.invites)
            account.sheet = .newInvite(Samples.newInvite)
        case "s213":
            store.showsStateGallery = true
            account.searchDraft = "pass"
            page(.search)
        case "s228":
            store.retryPage = { [weak store] in store?.path = [] }
            page(.notFound)
        default: return false
        }
        return true
    }
}
