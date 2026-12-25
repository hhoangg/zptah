import Foundation
import Observation

/// The signed-in account, from the server.
public struct AccountProfile: Hashable, Sendable {
    public var displayName: String
    public var handle: String
    public var invitesLeft: Int
    public init(displayName: String, handle: String, invitesLeft: Int) {
        self.displayName = displayName
        self.handle = handle
        self.invitesLeft = invitesLeft
    }

    /// The server takes 1 to 64 characters, trimmed.
    static func name(_ text: String) -> String? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty || text.count > 64 ? nil : text
    }
}

public struct PasskeyInfo: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var createdAt: Date
    public var lastUsedAt: Date?
    public var backedUp: Bool
    public init(id: String, name: String, createdAt: Date, lastUsedAt: Date?, backedUp: Bool) {
        self.id = id
        self.name = name
        self.createdAt = createdAt
        self.lastUsedAt = lastUsedAt
        self.backedUp = backedUp
    }
}

/// A signed-in browser or app (a cookie session).
public struct SignedInClient: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var isPhone: Bool
    public var lastSeenAt: Date
    public var current: Bool
    public init(id: String, name: String, isPhone: Bool, lastSeenAt: Date, current: Bool) {
        self.id = id
        self.name = name
        self.isPhone = isPhone
        self.lastSeenAt = lastSeenAt
        self.current = current
    }
}

public struct Invite: Identifiable, Hashable, Sendable {
    public var id: String
    public var createdAt: Date
    public var expiresAt: Date
    public var usedAt: Date?
    public var revokedAt: Date?
    /// The handle or name of who joined with it.
    public var usedBy: String?
    public init(id: String, createdAt: Date, expiresAt: Date, usedAt: Date? = nil, revokedAt: Date? = nil, usedBy: String? = nil) {
        self.id = id
        self.createdAt = createdAt
        self.expiresAt = expiresAt
        self.usedAt = usedAt
        self.revokedAt = revokedAt
        self.usedBy = usedBy
    }

    enum State: Hashable { case unused, joined, expired, revoked }

    func state(now: Date) -> State {
        if usedAt != nil { return .joined }
        if revokedAt != nil { return .revoked }
        return expiresAt <= now ? .expired : .unused
    }
}

public struct InviteList: Hashable, Sendable {
    public var invites: [Invite]
    public var granted: Int
    public var remaining: Int
    public init(invites: [Invite], granted: Int, remaining: Int) {
        self.invites = invites
        self.granted = granted
        self.remaining = remaining
    }
}

/// A new invite. The link holds the code, which the server shows once: it lives only while its sheet is open.
public struct NewInvite: Hashable, Sendable {
    /// Without the code, for the screen.
    public var address: String
    public var code: String
    public init(address: String, code: String) {
        self.address = address
        self.code = code
    }

    var link: String { "https://\(address)#invite=\(code.addingPercentEncoding(withAllowedCharacters: .alphanumerics.union(CharacterSet(charactersIn: "-_"))) ?? code)" }
}

/// The alerts of this phone (S77, S214 to S216).
public struct AlertSettings: Hashable, Sendable {
    public enum Permission: Hashable, Sendable { case notAsked, allowed, denied }

    /// The kinds of one computer, or of this phone when the computers are not set one by one. A `nil` kind has no alert.
    public struct Group: Identifiable, Hashable, Sendable {
        public var id: String
        public var title: String
        public var asks: Bool
        public var finished: Bool
        public var monos: Bool?
        public init(id: String, title: String, asks: Bool, finished: Bool, monos: Bool? = nil) {
            self.id = id
            self.title = title
            self.asks = asks
            self.finished = finished
            self.monos = monos
        }
    }

    public var permission: Permission
    public var on: Bool
    public var paused: Bool
    public var groups: [Group]
    /// Whether messages show their text ("Shown"), set on the computer; `nil` when it does not say.
    public var messageContent: String?
    public var hasWidgets: Bool
    public init(permission: Permission, on: Bool, paused: Bool, groups: [Group], messageContent: String? = nil, hasWidgets: Bool = false) {
        self.permission = permission
        self.on = on
        self.paused = paused
        self.groups = groups
        self.messageContent = messageContent
        self.hasWidgets = hasWidgets
    }

    public var allows: Bool { on && permission == .allowed }
}

/// What a test notification came back with.
public enum TestAlertResult: Hashable, Sendable {
    case sent, tooMany, off, unknownPhone, noAnswer

    var title: String {
        switch self {
        case .sent: "Sent"
        case .tooMany: "Too many tests"
        case .off: "Notifications are off"
        case .unknownPhone: "This phone is not known"
        case .noAnswer: "The push service did not answer"
        }
    }

    var note: String {
        switch self {
        case .sent: "It should appear in a few seconds."
        case .tooMany: "Try again in a few minutes."
        case .off: "Turn them on for this phone first."
        case .unknownPhone: "Turn notifications off and on again."
        case .noAnswer: "Try again."
        }
    }
}

public enum PreferencesSheet: Identifiable, Hashable, Sendable {
    case displayName
    case passkeyName(PasskeyInfo)
    case removePasskey(PasskeyInfo)
    case replaceCodes
    case signOut
    case signOutClient(SignedInClient)
    case signOutOthers
    case thisPhone
    case forgetPhone
    case newInvite(NewInvite)
    case revokeInvite(Invite)
    case deleteAccount

    public var id: String {
        switch self {
        case .displayName: "name"
        case .passkeyName(let key): "passkeyName \(key.id)"
        case .removePasskey(let key): "removePasskey \(key.id)"
        case .replaceCodes: "replaceCodes"
        case .signOut: "signOut"
        case .signOutClient(let client): "signOut \(client.id)"
        case .signOutOthers: "signOutOthers"
        case .thisPhone: "thisPhone"
        case .forgetPhone: "forgetPhone"
        case .newInvite(let invite): "invite \(invite.code)"
        case .revokeInvite(let invite): "revoke \(invite.id)"
        case .deleteAccount: "deleteAccount"
        }
    }
}

/// What the account and phone pages hold. It goes with the store: another account or computer starts empty.
@MainActor
@Observable
public final class AccountState {
    public var profile: AccountProfile?
    public var passkeys: [PasskeyInfo]?
    public var clients: [SignedInClient]?
    public var invites: InviteList?
    public var alerts: AlertSettings?
    public var testResult: TestAlertResult?
    public var sheet: PreferencesSheet?
    /// Why the last read or change did not work.
    public var problem: String?
    /// The server takes no new invites for now.
    public var invitesPaused = false
    public var busy = false
    /// What the search of the settings opens with (samples).
    public var searchDraft: String?

    public init() {}
}
