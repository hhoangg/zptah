import Foundation

/// One entry of the computer's vault, without its value: the list never carries one.
public struct VaultEntry: Identifiable, Hashable, Sendable {
    public var id: String
    public var name: String
    public var origin: String
    public var username: String
    public var note: String
    public init(id: String, name: String, origin: String = "", username: String = "", note: String = "") {
        self.id = id
        self.name = name
        self.origin = origin
        self.username = username
        self.note = note
    }

    /// The site as a row shows it: without `https://`, and with `http://`, which is not encrypted.
    public var site: String {
        guard let range = origin.range(of: "://"), !isUnencrypted else { return origin }
        return String(origin[range.upperBound...])
    }

    public var isUnencrypted: Bool { origin.lowercased().hasPrefix("http://") }

    public var subtitle: String {
        if origin.isEmpty { return "No site, Monos cannot type it" }
        return username.isEmpty ? site : "\(username) · \(site)"
    }

    /// Search looks at names, sites and usernames, never at values or notes.
    public func matches(_ query: String) -> Bool {
        let wanted = query.trimmingCharacters(in: .whitespaces)
        return wanted.isEmpty || [name, site, username].contains { $0.localizedCaseInsensitiveContains(wanted) }
    }
}

/// A vault value. It prints as dots, so it cannot reach a log, an error text or a crash report by accident.
public struct VaultSecret: Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    private let value: String
    public init(_ value: String) { self.value = value }
    /// The value itself, for showing it, copying it or sending it. Nothing else.
    public func reveal() -> String { value }
    public var isEmpty: Bool { value.isEmpty }
    public var utf8Count: Int { value.utf8.count }
    public var description: String { "••••" }
    public var debugDescription: String { "••••" }
    public var customMirror: Mirror { Mirror(self, children: [:]) }
}

/// What the form holds. The value is kept apart from the other fields, so it can be cleared on its own.
public struct VaultDraft: Sendable {
    public var name = ""
    public var value = VaultSecret("")
    public var origin = ""
    public var username = ""
    public var note = ""

    public init(name: String = "", value: String = "", origin: String = "", username: String = "", note: String = "") {
        self.name = name
        self.value = VaultSecret(value)
        self.origin = origin
        self.username = username
        self.note = note
    }

    public init(_ entry: VaultEntry) {
        self.init(name: entry.name, origin: entry.origin, username: entry.username, note: entry.note)
    }

    /// Whether leaving would lose something that was typed.
    public func differs(from entry: VaultEntry?) -> Bool {
        let start = entry.map { VaultDraft($0) } ?? VaultDraft()
        return !value.isEmpty || name != start.name || origin != start.origin || username != start.username || note != start.note
    }

    /// Whether saving over `entry` needs a passkey: a new value or site does.
    public func needsPasskey(over entry: VaultEntry) -> Bool {
        !value.isEmpty || origin.trimmed != entry.origin
    }
}

extension String {
    var trimmed: String { trimmingCharacters(in: .whitespacesAndNewlines) }
}

/// What is wrong with a field of the form, with the limits of the computer (`mono::vault`).
public struct VaultFieldErrors: Equatable, Sendable {
    public var name: String?
    public var value: String?
    public var origin: String?
    public var username: String?
    public var note: String?
    public init(name: String? = nil, value: String? = nil, origin: String? = nil, username: String? = nil, note: String? = nil) {
        self.name = name
        self.value = value
        self.origin = origin
        self.username = username
        self.note = note
    }

    public var isEmpty: Bool { self == VaultFieldErrors() }

    public static let maxName = 120, maxField = 512, maxNote = 2000, maxValue = 8192

    public static let siteForm = "Use only the address, like https://shop.example."
    public static let sharedSite = "Shared by many sites. Use the site itself."

    /// The checks the phone can make itself; the computer checks everything again.
    public static func check(_ draft: VaultDraft, adding: Bool) -> VaultFieldErrors {
        var errors = VaultFieldErrors()
        let name = draft.name.trimmed
        if name.isEmpty { errors.name = "A vault entry needs a name." }
        else if name.count > maxName { errors.name = "At most \(maxName) characters." }
        if adding, draft.value.isEmpty { errors.value = "A vault entry needs a value." }
        else if draft.value.utf8Count > maxValue { errors.value = "At most \(maxValue) bytes." }
        let origin = draft.origin.trimmed
        if origin.count > maxField { errors.origin = "At most \(maxField) characters." }
        else if !origin.isEmpty, !isSite(origin) { errors.origin = siteForm }
        if draft.username.trimmed.count > maxField { errors.username = "At most \(maxField) characters." }
        let note = draft.note.trimmed.count
        if note > maxNote { errors.note = "At most \(maxNote) characters. This has \(note)." }
        return errors
    }

    /// A host name, or an origin without a path, query or user name.
    private static func isSite(_ text: String) -> Bool {
        if text.contains(where: \.isWhitespace) { return false }
        var rest = Substring(text)
        if let scheme = text.range(of: "://") {
            guard ["http", "https"].contains(text[..<scheme.lowerBound].lowercased()) else { return false }
            rest = text[scheme.upperBound...]
        }
        if rest.hasSuffix("/") { rest = rest.dropLast() }
        return !rest.isEmpty && !rest.contains { "/?#@".contains($0) }
    }
}

/// Why something about the vault did not work. The words are the app's own: a computer's text is never shown, so
/// nothing it might quote can reach the screen.
public enum VaultFailure: Equatable, Sendable {
    case passkeyCancelled, rateLimited, gone, updateNeeded, unreadable, offline, lostControl, full, notSaved
    /// The save was sent and no answer came back.
    case maybeSaved
    case field(VaultFieldErrors)

    /// `code` is the computer's stable key; `message` is only matched against the texts of `mono::vault`.
    public static func from(code: String, message: String, fallback: VaultFailure) -> VaultFailure {
        switch code {
        case "rate_limited": return .rateLimited
        case "unsupported": return .updateNeeded
        case "read_only", "forbidden", "revoked": return .lostControl
        case "not_found": return .gone
        default: break
        }
        if message.hasPrefix("A vault entry named ") { return .field(VaultFieldErrors(name: "A vault entry with this name already exists.")) }
        if message.contains("public suffix") { return .field(VaultFieldErrors(origin: VaultFieldErrors.sharedSite)) }
        if message.hasPrefix("The site ") { return .field(VaultFieldErrors(origin: VaultFieldErrors.siteForm)) }
        if message.hasPrefix("The vault holds at most") { return .full }
        return fallback
    }
}

/// Thrown by a `VaultBackend`.
public struct VaultError: Error, Equatable {
    public let failure: VaultFailure
    public init(_ failure: VaultFailure) { self.failure = failure }
}
