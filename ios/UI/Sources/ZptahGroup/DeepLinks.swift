import Foundation

/// The links the share sheet and the widgets open the app with. `d` says which computer the thing is on.
public enum DeepLinks {
    public static let scheme = "zptah"

    public static func session(_ id: String, computer: String?) -> URL { link("session", id, computer) }
    public static func mono(_ id: String, computer: String?) -> URL { link("mono", id, computer) }

    public static let home = link("home")
    /// What waits for an answer.
    public static let inbox = link("inbox")
    public static let sessions = link("sessions")
    public static let newSession = link("new-session")
    /// The same places on one computer, for a widget that shows it.
    public static func inbox(computer: String) -> URL { link("inbox", nil, computer) }
    public static func sessions(computer: String) -> URL { link("sessions", nil, computer) }
    public static func newSession(computer: String) -> URL { link("new-session", nil, computer) }
    public static let widgetSettings = link("widget-settings")
    public static let pair = link("pair")

    public static func computer(of url: URL) -> String? {
        URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "d" }?.value
    }

    private static func link(_ host: String, _ id: String? = nil, _ computer: String? = nil) -> URL {
        var parts = URLComponents()
        parts.scheme = scheme
        parts.host = host
        if let id { parts.path = "/" + id }
        if let computer { parts.queryItems = [URLQueryItem(name: "d", value: computer)] }
        return parts.url ?? URL(string: "zptah://home")!
    }
}
