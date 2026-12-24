import Foundation

/// What the user marked on this phone only: reactions and "unread". Nothing of it goes to the computer.
public struct LocalMarks {
    private let defaults: UserDefaults?

    /// `nil` keeps nothing (samples and tests).
    public init(defaults: UserDefaults? = .standard) { self.defaults = defaults }

    /// Forgets the marks of the account's chats. Which agents the list leaves out is about this phone and stays.
    public func clear() {
        for key in ["zptah.hiddenMonos", "zptah.reactions", "zptah.unread"] { defaults?.removeObject(forKey: key) }
    }

    /// Forgets the marks of these chats: their computer was forgotten.
    public func forget(_ chats: [ChatRef]) {
        let keys = Set(chats.map(Self.key))
        if let reactions = defaults?.dictionary(forKey: "zptah.reactions") { defaults?.set(reactions.filter { !keys.contains($0.key) }, forKey: "zptah.reactions") }
        if let unread = defaults?.stringArray(forKey: "zptah.unread") { defaults?.set(unread.filter { !keys.contains($0) }, forKey: "zptah.unread") }
        if let hidden = defaults?.stringArray(forKey: "zptah.hiddenMonos") {
            let monos = Set(chats.filter { $0.kind == .mono }.map(\.id))
            defaults?.set(hidden.filter { !monos.contains($0) }, forKey: "zptah.hiddenMonos")
        }
    }

    private static func key(_ chat: ChatRef) -> String { "\(chat.kind == .mono ? "mono" : "session")/\(chat.id)" }

    /// The agents the session list leaves out, kept for every project.
    var hiddenAgents: Set<String> {
        get { Set(defaults?.stringArray(forKey: "zptah.hiddenAgents") ?? []) }
        nonmutating set { defaults?.set(newValue.sorted(), forKey: "zptah.hiddenAgents") }
    }

    var hiddenMonos: Set<String> {
        get { Set(defaults?.stringArray(forKey: "zptah.hiddenMonos") ?? []) }
        nonmutating set { defaults?.set(newValue.sorted(), forKey: "zptah.hiddenMonos") }
    }

    func reactions(in chat: ChatRef) -> [String: String] {
        (defaults?.dictionary(forKey: "zptah.reactions") as? [String: [String: String]])?[Self.key(chat)] ?? [:]
    }

    func setReactions(_ reactions: [String: String], in chat: ChatRef) {
        var all = defaults?.dictionary(forKey: "zptah.reactions") as? [String: [String: String]] ?? [:]
        all[Self.key(chat)] = reactions.isEmpty ? nil : reactions
        defaults?.set(all, forKey: "zptah.reactions")
    }

    public func isUnread(_ chat: ChatRef) -> Bool { (defaults?.stringArray(forKey: "zptah.unread") ?? []).contains(Self.key(chat)) }

    public func setUnread(_ unread: Bool, _ chat: ChatRef) {
        var all = Set(defaults?.stringArray(forKey: "zptah.unread") ?? [])
        if unread { all.insert(Self.key(chat)) } else { all.remove(Self.key(chat)) }
        defaults?.set(all.sorted(), forKey: "zptah.unread")
    }
}
