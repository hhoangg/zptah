import Foundation
import Security

// The rules for what this phone keeps in the Keychain, apart from the Keychain itself (`Storage.swift`), so
// `ios/scripts/test-swift.sh` can test them with a store that fails.

struct SecretError: LocalizedError {
    let status: OSStatus
    var errorDescription: String? { "The iPhone's Keychain cannot be used now (error \(status)). Unlock the phone and try again." }
}

/// Reading throws unless the item is there or certainly is not: an error must never look like "nothing saved".
protocol SecretStore {
    func read(_ account: String) throws -> Data?
    /// Replaces the item in one step; a failure keeps the old one.
    func write(_ data: Data, for account: String) throws
    func remove(_ account: String) throws
    func accounts() throws -> [String]
}

enum KeychainKey {
    /// The `__Host-mc_session` cookie value.
    static let sessionCookie = "session-cookie"
    /// The server origin that issued `sessionCookie`; the cookie is only sent back there (see `SessionCookie`).
    static let sessionCookieOrigin = "session-cookie-origin"
    /// X25519 private key of this device (32 bytes). Never leaves the Keychain except to the Rust core.
    static let devicePrivateKey = "device-private-key"
    static let pinPrefix = "pin-"
    static func desktopPin(_ desktopId: String) -> String { pinPrefix + desktopId }
}

struct PhoneSecrets {
    let store: any SecretStore

    /// What a Keychain read means. Only "not found" is nothing.
    static func found(_ status: OSStatus, _ data: Data?) throws -> Data? {
        switch status {
        case errSecSuccess:
            guard let data else { throw SecretError(status: errSecDecode) }
            return data
        case errSecItemNotFound: return nil
        default: throw SecretError(status: status)
        }
    }

    /// The device key, made by `create` when there is none yet. `isNew` means the server does not know it.
    func deviceKey(create: () -> Data) throws -> (key: Data, isNew: Bool) {
        if let key = try store.read(KeychainKey.devicePrivateKey) { return (key, false) }
        let key = create()
        try store.write(key, for: KeychainKey.devicePrivateKey)
        return (key, true)
    }

    func pin(_ desktopId: String) throws -> Data? { try store.read(KeychainKey.desktopPin(desktopId)) }
    func savePin(_ desktopId: String, _ key: Data) throws { try store.write(key, for: KeychainKey.desktopPin(desktopId)) }

    /// Makes the next `deviceKey` a new one. The pins stay: this is about who the phone is, not whom it trusts, and
    /// the server can bring it about by saying it does not know the phone.
    func dropDeviceKey() throws { try store.remove(KeychainKey.devicePrivateKey) }

    /// Forgets this phone: its key, and with it every pinned computer key. There is no way to drop a pin alone, because
    /// the next key would be accepted without a check. The device key goes first: while it is there the pins stay.
    func forgetPhone() throws {
        try dropDeviceKey()
        for account in try store.accounts() where account.hasPrefix(KeychainKey.pinPrefix) { try store.remove(account) }
    }
}
