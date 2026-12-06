import Foundation
import Security

/// Secrets live in the Keychain, readable after the first unlock and never synced or backed up to another device.
enum Keychain {
    private static let service = "app.zptah.ios"

    static func data(_ account: String) -> Data? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess else { return nil }
        return item as? Data
    }

    @discardableResult
    static func set(_ data: Data?, for account: String) -> Bool {
        let base: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(base as CFDictionary)
        guard let data else { return true }
        var add = base
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    static func string(_ account: String) -> String? { data(account).flatMap { String(data: $0, encoding: .utf8) } }
    static func set(_ string: String?, for account: String) { set(string?.data(using: .utf8), for: account) }
}

enum KeychainKey {
    /// The `__Host-mc_session` cookie value.
    static let sessionCookie = "session-cookie"
    /// X25519 private key of this device (32 bytes). Never leaves the Keychain except to the Rust core.
    static let devicePrivateKey = "device-private-key"
    static func desktopPin(_ desktopId: String) -> String { "pin-\(desktopId)" }
}

/// Non-secret preferences.
final class Preferences: ObservableObject {
    static let defaultBaseURL = "https://monoptah.hypercoding.dev"
    private let defaults = UserDefaults.standard

    @Published var baseURL: String { didSet { defaults.set(baseURL, forKey: "baseURL") } }
    /// The server device id the Worker gave this app's key.
    @Published var deviceId: String? { didSet { defaults.set(deviceId, forKey: "deviceId") } }
    @Published var lastDesktopId: String? { didSet { defaults.set(lastDesktopId, forKey: "lastDesktopId") } }
    /// Off by default. When on, low-accuracy background location keeps the relay connection alive.
    @Published var keepAlive: Bool { didSet { defaults.set(keepAlive, forKey: "keepAlive") } }
    @Published var notifyFinished: Bool { didSet { defaults.set(notifyFinished, forKey: "notifyFinished") } }

    init() {
        baseURL = defaults.string(forKey: "baseURL") ?? Self.defaultBaseURL
        deviceId = defaults.string(forKey: "deviceId")
        lastDesktopId = defaults.string(forKey: "lastDesktopId")
        keepAlive = defaults.bool(forKey: "keepAlive")
        notifyFinished = defaults.object(forKey: "notifyFinished") as? Bool ?? true
    }

    /// `https://host[:port]` without a trailing slash, or nil when the text is not an https URL (http only for localhost).
    static func normalized(_ text: String) -> String? {
        guard var components = URLComponents(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
              let scheme = components.scheme?.lowercased(), let host = components.host, !host.isEmpty else { return nil }
        let local = host == "localhost" || host == "127.0.0.1"
        guard scheme == "https" || (scheme == "http" && local) else { return nil }
        components.path = ""; components.query = nil; components.fragment = nil
        return components.string
    }
}

enum Base64URL {
    static func encode(_ data: Data) -> String {
        data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
    }

    static func decode(_ text: String) -> Data? {
        var s = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while s.count % 4 != 0 { s += "=" }
        return Data(base64Encoded: s)
    }
}
