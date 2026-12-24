import Foundation

/// A shell on the computer. Opening one needs a passkey check for each terminal, so only a backend that can make one
/// conforms: the released app cannot, and shows no way in.
@MainActor public protocol TerminalBackend: Backend {
    /// The overview of the computer gets a row for it.
    var listsTerminals: Bool { get }
    /// Folders inside the project that a terminal can start in, the root first.
    func terminalFolders(project: String) -> [String]
    /// Asks for the passkey, then opens. Returns the id.
    func openTerminal(project: String, folder: String) async throws -> String
    /// Keys as the shell gets them. Never sent again after a lost connection.
    func type(_ keys: String, in id: String) async
    func closeTerminal(_ id: String) async throws
}

extension AppStore {
    public var terminalBackend: (any TerminalBackend)? { backend as? any TerminalBackend }

    /// A read-only phone sends nothing.
    var canTypeInTerminal: Bool { canAnswerNow }
}
