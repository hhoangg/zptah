import Foundation
import Security

/// What the share extension needs to send, and nothing else. The app writes it while it is signed in; signing out and
/// `clearAccount()` remove it, and then the extension says "Not signed in". It holds secrets, so it lives only in the
/// shared Keychain group, never in a file.
public struct ShareTicket: Codable, Equatable, Sendable {
    public struct Computer: Codable, Equatable, Identifiable, Sendable {
        public var id: String
        public var name: String
        /// The key the app pinned. A computer without a pin is left out: the extension never trusts a key on first use.
        public var publicKey: Data

        public init(id: String, name: String, publicKey: Data) {
            self.id = id
            self.name = name
            self.publicKey = publicKey
        }
    }

    public var server: String
    public var userId: String
    public var deviceId: String
    public var cookie: String
    public var privateKey: Data
    public var computers: [Computer]
    public var lastDesktopId: String?

    public init(server: String, userId: String, deviceId: String, cookie: String, privateKey: Data, computers: [Computer], lastDesktopId: String?) {
        self.server = server
        self.userId = userId
        self.deviceId = deviceId
        self.cookie = cookie
        self.privateKey = privateKey
        self.computers = computers
        self.lastDesktopId = lastDesktopId
    }

    /// The same phone of the same account: what was chosen and loaded under one is not used under another.
    public func isSameAccount(as other: ShareTicket) -> Bool {
        server == other.server && userId == other.userId && deviceId == other.deviceId
    }
}

public protocol TicketStore: Sendable {
    /// `nil` only when there is certainly none; a Keychain that cannot be read throws.
    func read() throws -> ShareTicket?
    func write(_ ticket: ShareTicket) throws
    func remove() throws
}

public struct TicketError: Error, Equatable { public let status: OSStatus }

public struct KeychainTicketStore: TicketStore {
    static let service = "app.zptah.ios.share"
    static let account = "ticket"
    /// The share sheet only opens on an unlocked phone, so the strictest class works.
    static let accessibility = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
    let group: String?

    public init(group: String? = AppGroup.keychainGroup) { self.group = group }

    private var query: [String: Any] {
        var query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: Self.service, kSecAttrAccount as String: Self.account]
        if let group { query[kSecAttrAccessGroup as String] = group }
        return query
    }

    public func read() throws -> ShareTicket? {
        var query = query
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = item as? Data else { throw TicketError(status: status) }
        return try JSONDecoder().decode(ShareTicket.self, from: data)
    }

    public func write(_ ticket: ShareTicket) throws {
        let values: [String: Any] = [kSecValueData as String: try JSONEncoder().encode(ticket), kSecAttrAccessible as String: Self.accessibility]
        var status = SecItemUpdate(query as CFDictionary, values as CFDictionary)
        if status == errSecItemNotFound { status = SecItemAdd(query.merging(values) { $1 } as CFDictionary, nil) }
        guard status == errSecSuccess else { throw TicketError(status: status) }
    }

    public func remove() throws {
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw TicketError(status: status) }
    }
}
