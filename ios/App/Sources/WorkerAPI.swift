import Foundation

struct APIError: LocalizedError {
    let status: Int
    let code: String?
    let message: String
    /// Seconds, from `Retry-After`.
    var retryAfter: Int?
    var errorDescription: String? { message }
    var needsLogin: Bool { status == 401 }
}

/// The Worker's `/api` routes the PWA uses, with the same cookie session. Cookies are handled by hand: the
/// session cookie lives in the Keychain, never in HTTPCookieStorage. Non-GET calls carry `Origin` (the Worker's
/// own origin, `RP_ORIGIN`), `X-Monoptah-CSRF: 1` and a JSON body, exactly like the PWA (security.md 3.4).
final class WorkerAPI {
    static let cookieName = "__Host-mc_session"
    let baseURL: String
    private let session: URLSession
    #if DEBUG
    /// The tests answer the calls here.
    static var testProtocols: [AnyClass] = []
    #endif

    init(baseURL: String) {
        self.baseURL = baseURL
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.urlCache = nil
        config.timeoutIntervalForRequest = 20
        #if DEBUG
        config.protocolClasses = Self.testProtocols + (config.protocolClasses ?? [])
        #endif
        session = URLSession(configuration: config)
    }

    /// Only the cookie this origin issued; never one from a previously configured server.
    var cookie: String? { SessionCookie.value(for: baseURL) }

    func call(_ method: String, _ path: String, body: [String: Any]? = nil) async throws -> [String: Any] {
        try await call(method, path, body: body, cookie: cookie)
    }

    /// `cookie` is the session the call belongs to. An answer that arrives when another one is in place (signed out,
    /// or signed in again meanwhile) does not touch that one.
    private func call(_ method: String, _ path: String, body: [String: Any]?, cookie: String?) async throws -> [String: Any] {
        guard let url = URL(string: baseURL + path) else { throw APIError(status: 0, code: "invalid", message: "Bad server address") }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let cookie { request.setValue("\(Self.cookieName)=\(cookie)", forHTTPHeaderField: "Cookie") }
        if method != "GET" {
            request.setValue(baseURL, forHTTPHeaderField: "Origin")
            request.setValue("1", forHTTPHeaderField: "X-Monoptah-CSRF")
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.httpBody = try JSONSerialization.data(withJSONObject: body ?? [:])
        }
        let (data, response) = try await session.data(for: request)
        let http = response as? HTTPURLResponse
        let status = http?.statusCode ?? 0
        let isCurrent = cookie == self.cookie
        if isCurrent, let setCookie = http?.value(forHTTPHeaderField: "Set-Cookie") { storeCookie(from: setCookie) }
        let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        guard (200..<300).contains(status) else {
            let error = json["error"] as? [String: Any]
            let code = error?["code"] as? String ?? json["code"] as? String
            let message = error?["message"] as? String ?? json["message"] as? String ?? "Request failed (\(status))"
            if status == 401, isCurrent { SessionCookie.clear(for: baseURL) }
            throw APIError(status: status, code: code, message: message, retryAfter: http?.value(forHTTPHeaderField: "Retry-After").flatMap { Int($0) })
        }
        return json
    }

    /// Keeps the session cookie from a `Set-Cookie` header.
    private func storeCookie(from header: String) {
        guard let value = CookieScope.update(fromSetCookie: header, name: Self.cookieName) else { return }
        SessionCookie.store(value.isEmpty ? nil : value, from: baseURL)
    }

    // MARK: Routes (web/protocol/src/api.ts)

    func loginOptions() async throws -> (challengeId: String, options: [String: Any]) {
        let json = try await call("POST", "/api/auth/login/options")
        guard let id = json["challengeId"] as? String, let options = json["options"] as? [String: Any] else {
            throw APIError(status: 0, code: "invalid", message: "Unexpected sign-in answer")
        }
        return (id, options)
    }

    func loginVerify(challengeId: String, credential: [String: Any]) async throws -> [String: Any] {
        try await call("POST", "/api/auth/login/verify", body: ["challengeId": challengeId, "response": credential])
    }

    func me() async throws -> [String: Any] { try await call("GET", "/api/me") }

    /// Ten new codes, shown once. Needs a passkey used in the last five minutes.
    func regenerateRecoveryCodes() async throws -> (codes: [String], batch: Int) {
        let json = try await call("POST", "/api/recovery-codes/regenerate")
        guard let codes = json["recoveryCodes"] as? [String], !codes.isEmpty, let batch = json["batch"] as? Int else {
            throw APIError(status: 0, code: "invalid", message: "Unexpected recovery code answer")
        }
        return (codes, batch)
    }

    func acknowledgeRecoveryCodes(batch: Int) async throws {
        _ = try await call("POST", "/api/recovery-codes/ack", body: ["batch": batch])
    }

    /// Takes the session off this phone at once; `logout` then ends it on the server.
    func takeCookie() -> String? {
        let cookie = cookie
        SessionCookie.clear(for: baseURL)
        return cookie
    }

    /// `false` when the server could not be told, so the session is still listed there.
    @discardableResult
    func logout(cookie: String?, deviceId: String?) async -> Bool {
        guard let cookie else { return true }
        do {
            _ = try await call("POST", "/api/auth/logout", body: deviceId.map { ["deviceId": $0] } ?? [:], cookie: cookie)
        } catch let error as APIError where error.needsLogin {
            return true
        } catch {
            return false
        }
        return true
    }

    func registerDevice(name: String, publicKey: Data) async throws -> String {
        let json = try await call("POST", "/api/devices", body: ["name": name, "publicKey": Base64URL.encode(publicKey)])
        guard let id = json["deviceId"] as? String else { throw APIError(status: 0, code: "invalid", message: "Unexpected device answer") }
        return id
    }

    func forgetDevice(_ id: String) async throws { _ = try await call("DELETE", "/api/devices/\(id)") }

    func desktops() async throws -> [Desktop] {
        let json = try await call("GET", "/api/desktops")
        return (json["desktops"] as? [[String: Any]] ?? []).compactMap(Desktop.init)
    }

    /// The directory entry the device pins: X25519 public key (base64url) and its fingerprint.
    func directory(_ desktopId: String) async throws -> DirectoryKey {
        let json = try await call("GET", "/api/desktops/\(desktopId)")
        guard let key = (json["publicKey"] as? String).flatMap(Base64URL.decode), let fp = json["fingerprint"] as? String else {
            throw APIError(status: 0, code: "invalid", message: "Unexpected desktop answer")
        }
        return DirectoryKey(publicKey: key, fingerprint: fp)
    }

    /// `avatar` is left out when it did not change; `NSNull` goes back to initials.
    func updateDesktop(_ id: String, name: String, color: String?, avatar: Any?) async throws {
        var body: [String: Any] = ["name": name]
        if let color { body["color"] = color }
        if let avatar { body["avatar"] = avatar }
        _ = try await call("PATCH", "/api/desktops/\(id)", body: body)
    }

    /// The computers linked to this one.
    func peers(_ desktopId: String) async throws -> [[String: Any]] {
        try await call("GET", "/api/desktops/\(desktopId)/peers")["peers"] as? [[String: Any]] ?? []
    }

    /// Asks the desktop for access (idempotent).
    func requestGrant(desktopId: String, deviceId: String) async throws -> GrantAnswer {
        do {
            let json = try await call("POST", "/api/desktops/\(desktopId)/grants", body: ["deviceId": deviceId])
            return (json["grant"] as? [String: Any])?["state"] as? String == "revoked" ? .revoked : .granted
        } catch let error as APIError {
            guard let answer = GrantAnswer(status: error.status, code: error.code) else { throw error }
            return answer
        }
    }
}

struct Desktop: Identifiable, Hashable {
    let id: String
    let name: String
    let online: Bool
    let pendingCount: Int
    let os: String?
    let color: String?
    /// "emoji" or "image"; `nil` shows initials.
    let avatarKind: String?
    let emoji: String?
    let appVersion: String?
    let lastSeenAt: Date?

    init?(_ json: [String: Any]) {
        guard let id = json["id"] as? String, let name = json["name"] as? String else { return nil }
        self.id = id
        self.name = name
        online = json["online"] as? Bool ?? false
        pendingCount = json["pendingCount"] as? Int ?? 0
        os = json["os"] as? String
        color = json["color"] as? String
        let avatar = json["avatar"] as? [String: Any]
        avatarKind = avatar?["kind"] as? String
        emoji = avatar?["emoji"] as? String
        appVersion = json["appVersion"] as? String
        lastSeenAt = (json["lastSeenAt"] as? Double).map { Date(timeIntervalSince1970: $0 / 1000) }
    }
}
