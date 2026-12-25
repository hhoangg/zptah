import Foundation

/// What this phone sees of one computer (S24). Only what the computer lists is here; it decides what a change may do.
public struct PhoneSelection: Equatable, Sendable {
    public struct Item: Identifiable, Hashable, Sendable {
        /// The project or Mono id when it is shared, else the computer's handle for adding it.
        public var id: String
        public var name: String
        public var note: String?
        public var shared: Bool
        public var picked: Bool

        public init(id: String, name: String, note: String? = nil, shared: Bool, picked: Bool? = nil) {
            self.id = id
            self.name = name
            self.note = note
            self.shared = shared
            self.picked = picked ?? shared
        }
    }

    public var projects: [Item]
    public var monos: [Item]
    /// The ids granted now; `nil` is everything, new ones included.
    public var grantedProjects: [String]?
    public var grantedMonos: [String]?
    public var shareNewProjects: Bool

    public init(projects: [Item], monos: [Item], grantedProjects: [String]?, grantedMonos: [String]?) {
        self.projects = projects
        self.monos = monos
        self.grantedProjects = grantedProjects
        self.grantedMonos = grantedMonos
        shareNewProjects = grantedProjects == nil
    }
}

@MainActor
public protocol SelectionBackend: AnyObject {
    /// Adding to what the phone sees needs a fresh passkey check. Without that it can only be narrowed.
    var canWiden: Bool { get }
    /// Settings gets a row for it. The design reaches it through pages this app does not have yet.
    var listsInSettings: Bool { get }
    func selection() async throws -> PhoneSelection
    func save(_ selection: PhoneSelection) async throws
}
