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
    /// The server origin that issued `sessionCookie`; the cookie is only sent back there (see `SessionCookie`).
    static let sessionCookieOrigin = "session-cookie-origin"
    /// X25519 private key of this device (32 bytes). Never leaves the Keychain except to the Rust core.
    static let devicePrivateKey = "device-private-key"
    static func desktopPin(_ desktopId: String) -> String { "pin-\(desktopId)" }
}

/// The session cookie, bound to the origin that set it. A cookie saved without an origin (older builds) or for
/// another origin is never returned, so it cannot be sent to a different server.
enum SessionCookie {
    static func value(for origin: String) -> String? {
        CookieScope.value(stored: Keychain.string(KeychainKey.sessionCookie),
                          storedOrigin: Keychain.string(KeychainKey.sessionCookieOrigin), for: origin)
    }

    static func store(_ value: String?, from origin: String) {
        Keychain.set(value, for: KeychainKey.sessionCookie)
        Keychain.set(value == nil ? nil : origin, for: KeychainKey.sessionCookieOrigin)
    }

    /// Clears the cookie only when it belongs to `origin`, so another server's 401 cannot sign the user out.
    static func clear(for origin: String) {
        if value(for: origin) != nil { store(nil, from: origin) }
    }
}

/// Non-secret preferences.
final class Preferences: ObservableObject {
    static let defaultBaseURL = "https://zptah.app"
    private let defaults = UserDefaults.standard

    @Published var baseURL: String { didSet { defaults.set(baseURL, forKey: "baseURL") } }
    /// The server device id the Worker gave this app's key.
    @Published var deviceId: String? { didSet { defaults.set(deviceId, forKey: "deviceId") } }
    @Published var lastDesktopId: String? { didSet { defaults.set(lastDesktopId, forKey: "lastDesktopId") } }
    /// The handle last signed in, shown on the signed-out screen. Not a secret.
    @Published var lastHandle: String? { didSet { defaults.set(lastHandle, forKey: "lastHandle") } }
    /// Off by default. When on, low-accuracy background location keeps the relay connection alive.
    @Published var keepAlive: Bool { didSet { defaults.set(keepAlive, forKey: "keepAlive") } }
    @Published var notifyFinished: Bool { didSet { defaults.set(notifyFinished, forKey: "notifyFinished") } }
    @Published var notifyAsks: Bool { didSet { defaults.set(notifyAsks, forKey: "notifyAsks") } }
    /// The two first-run steps were shown.
    @Published var onboarded: Bool { didSet { defaults.set(onboarded, forKey: "onboarded") } }

    /// The saved server address, or the default.
    static var storedBaseURL: String { UserDefaults.standard.string(forKey: "baseURL") ?? defaultBaseURL }

    init() {
        baseURL = Self.storedBaseURL
        deviceId = defaults.string(forKey: "deviceId")
        lastDesktopId = defaults.string(forKey: "lastDesktopId")
        lastHandle = defaults.string(forKey: "lastHandle")
        keepAlive = defaults.bool(forKey: "keepAlive")
        notifyFinished = defaults.object(forKey: "notifyFinished") as? Bool ?? true
        notifyAsks = defaults.object(forKey: "notifyAsks") as? Bool ?? true
        onboarded = defaults.bool(forKey: "onboarded")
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
