import Foundation

struct APIError: LocalizedError {
    let status: Int
    let code: String?
    let message: String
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

    init(baseURL: String) {
        self.baseURL = baseURL
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.urlCache = nil
        config.timeoutIntervalForRequest = 20
        session = URLSession(configuration: config)
    }

    /// Only the cookie this origin issued; never one from a previously configured server.
    var cookie: String? { SessionCookie.value(for: baseURL) }

    func call(_ method: String, _ path: String, body: [String: Any]? = nil) async throws -> [String: Any] {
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
        if let setCookie = http?.value(forHTTPHeaderField: "Set-Cookie") { storeCookie(from: setCookie) }
        let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        guard (200..<300).contains(status) else {
            let error = json["error"] as? [String: Any]
            let code = error?["code"] as? String ?? json["code"] as? String
            let message = error?["message"] as? String ?? json["message"] as? String ?? "Request failed (\(status))"
            if status == 401 { SessionCookie.clear(for: baseURL) }
            throw APIError(status: status, code: code, message: message)
        }
        return json
    }

    /// Keeps the session cookie from a `Set-Cookie` header (several cookies may be folded into one header).
    private func storeCookie(from header: String) {
        for part in header.components(separatedBy: ",") {
            let pair = part.trimmingCharacters(in: .whitespaces).components(separatedBy: ";").first ?? ""
            guard pair.hasPrefix(Self.cookieName + "=") else { continue }
            let value = String(pair.dropFirst(Self.cookieName.count + 1))
            let cleared = part.lowercased().contains("max-age=0") || value.isEmpty
            SessionCookie.store(cleared ? nil : value, from: baseURL)
        }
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

    func logout(deviceId: String?) async {
        _ = try? await call("POST", "/api/auth/logout", body: deviceId.map { ["deviceId": $0] } ?? [:])
        SessionCookie.clear(for: baseURL)
    }

    func registerDevice(name: String, publicKey: Data) async throws -> String {
        let json = try await call("POST", "/api/devices", body: ["name": name, "publicKey": Base64URL.encode(publicKey)])
        guard let id = json["deviceId"] as? String else { throw APIError(status: 0, code: "invalid", message: "Unexpected device answer") }
        return id
    }

    func desktops() async throws -> [Desktop] {
        let json = try await call("GET", "/api/desktops")
        return (json["desktops"] as? [[String: Any]] ?? []).compactMap(Desktop.init)
    }

    /// The directory entry the device pins: X25519 public key (base64url) and its fingerprint.
    func directory(_ desktopId: String) async throws -> (publicKey: Data, fingerprint: String) {
        let json = try await call("GET", "/api/desktops/\(desktopId)")
        guard let key = (json["publicKey"] as? String).flatMap(Base64URL.decode), let fp = json["fingerprint"] as? String else {
            throw APIError(status: 0, code: "invalid", message: "Unexpected desktop answer")
        }
        return (key, fp)
    }

    /// Asks the desktop for access (idempotent). Returns the grant state: `pending`, `confirmed` or `revoked`.
    func requestGrant(desktopId: String, deviceId: String) async throws -> String {
        let json = try await call("POST", "/api/desktops/\(desktopId)/grants", body: ["deviceId": deviceId])
        return (json["grant"] as? [String: Any])?["state"] as? String ?? "pending"
    }
}

struct Desktop: Identifiable, Hashable {
    let id: String
    let name: String
    let online: Bool
    let pendingCount: Int
    let os: String?

    init?(_ json: [String: Any]) {
        guard let id = json["id"] as? String, let name = json["name"] as? String else { return nil }
        self.id = id
        self.name = name
        online = json["online"] as? Bool ?? false
        pendingCount = json["pendingCount"] as? Int ?? 0
        os = json["os"] as? String
    }
}
