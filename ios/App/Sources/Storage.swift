import Foundation
import Security

/// Secrets live in the Keychain, readable after the first unlock and never synced or backed up to another device.
/// The rules for the device key and the pins are in `PhoneSecrets`.
struct Keychain: SecretStore {
    private static let service = "app.zptah.ios"

    private static func query(_ account: String?) -> [String: Any] {
        var query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service]
        if let account { query[kSecAttrAccount as String] = account }
        return query
    }

    func read(_ account: String) throws -> Data? {
        var query = Self.query(account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        return try PhoneSecrets.found(status, item as? Data)
    }

    func write(_ data: Data, for account: String) throws {
        let values: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        var status = SecItemUpdate(Self.query(account) as CFDictionary, values as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(Self.query(account).merging(values) { $1 } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw SecretError(status: status) }
    }

    func remove(_ account: String) throws {
        let status = SecItemDelete(Self.query(account) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw SecretError(status: status) }
    }

    func accounts() throws -> [String] {
        var query = Self.query(nil)
        query[kSecReturnAttributes as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitAll
        var items: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &items)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess else { throw SecretError(status: status) }
        return (items as? [[String: Any]] ?? []).compactMap { $0[kSecAttrAccount as String] as? String }
    }
}

/// The session cookie, bound to the origin that set it. A cookie saved without an origin (older builds) or for
/// another origin is never returned, so it cannot be sent to a different server.
enum SessionCookie {
    /// Replaced by a test that fails.
    static var secrets: any SecretStore = Keychain()
    private static let removalFailed = "cookieRemovalFailed"

    static func value(for origin: String) -> String? {
        // One that could not be removed is signed out all the same, and is tried again until it is gone.
        if UserDefaults.standard.bool(forKey: removalFailed) {
            remove()
            return nil
        }
        return CookieScope.value(stored: string(KeychainKey.sessionCookie),
                          storedOrigin: string(KeychainKey.sessionCookieOrigin), for: origin)
    }

    static func store(_ value: String?, from origin: String) {
        guard let value else { return remove() }
        do {
            try secrets.write(Data(value.utf8), for: KeychainKey.sessionCookie)
            try secrets.write(Data(origin.utf8), for: KeychainKey.sessionCookieOrigin)
            UserDefaults.standard.removeObject(forKey: removalFailed)
        } catch {
            // It only means signing in again.
        }
    }

    private static func remove() {
        do {
            try secrets.remove(KeychainKey.sessionCookie)
            try secrets.remove(KeychainKey.sessionCookieOrigin)
            UserDefaults.standard.removeObject(forKey: removalFailed)
        } catch {
            UserDefaults.standard.set(true, forKey: removalFailed)
        }
    }

    private static func string(_ account: String) -> String? { (try? secrets.read(account)).flatMap { String(data: $0, encoding: .utf8) } }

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
    /// The user id everything kept on this phone belongs to. `nil` after signing out.
    @Published var owner: String? { didSet { defaults.set(owner, forKey: "owner") } }
    @Published var lastDesktopId: String? { didSet { defaults.set(lastDesktopId, forKey: "lastDesktopId") } }
    /// The handle last signed in, shown on the signed-out screen. Not a secret.
    @Published var lastHandle: String? { didSet { defaults.set(lastHandle, forKey: "lastHandle") } }
    /// Off by default. When on, low-accuracy background location keeps the relay connection alive.
    @Published var keepAlive: Bool { didSet { defaults.set(keepAlive, forKey: "keepAlive") } }
    @Published var notifyFinished: Bool { didSet { defaults.set(notifyFinished, forKey: "notifyFinished") } }
    @Published var notifyAsks: Bool { didSet { defaults.set(notifyAsks, forKey: "notifyAsks") } }
    /// "Allow notifications" and "Pause all" of the alerts page. iOS has its own permission on top.
    @Published var alertsOn: Bool { didSet { defaults.set(alertsOn, forKey: "alertsOn") } }
    @Published var alertsPaused: Bool { didSet { defaults.set(alertsPaused, forKey: "alertsPaused") } }
    /// Computers this phone was forgotten by or lost its access to: nothing of theirs is shown outside the app.
    @Published var lostAccess: [String] { didSet { defaults.set(lostAccess, forKey: "lostAccess") } }
    /// The two first-run steps were shown.
    @Published var onboarded: Bool { didSet { defaults.set(onboarded, forKey: "onboarded") } }

    /// The saved server address, or the default.
    static var storedBaseURL: String { UserDefaults.standard.string(forKey: "baseURL") ?? defaultBaseURL }

    init() {
        baseURL = Self.storedBaseURL
        deviceId = defaults.string(forKey: "deviceId")
        owner = defaults.string(forKey: "owner")
        lastDesktopId = defaults.string(forKey: "lastDesktopId")
        lastHandle = defaults.string(forKey: "lastHandle")
        keepAlive = defaults.bool(forKey: "keepAlive")
        notifyFinished = defaults.object(forKey: "notifyFinished") as? Bool ?? true
        notifyAsks = defaults.object(forKey: "notifyAsks") as? Bool ?? true
        alertsOn = defaults.object(forKey: "alertsOn") as? Bool ?? true
        alertsPaused = defaults.bool(forKey: "alertsPaused")
        onboarded = defaults.bool(forKey: "onboarded")
        lostAccess = defaults.stringArray(forKey: "lostAccess") ?? []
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
