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

    /// Keys for a terminal, in the order they were typed. A terminal that is not live takes none.
    func typeInTerminal(_ keys: String, _ id: String) {
        guard canTypeInTerminal, let backend = terminalBackend else { return }
        terminal.enqueue(id) { await backend.type(keys, in: id) }
    }

    /// Pasted text as `xterm` sends it: marked as pasted when the program asks for that, else several lines are
    /// asked about, since each would run.
    func pasteInTerminal(_ text: String, _ id: String) {
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        // No escape codes from the clipboard: one could end the paste mark early.
        let clean = String(String.UnicodeScalarView(lines.unicodeScalars.filter { $0 == "\n" || $0 == "\t" || $0.properties.generalCategory != .control }))
        guard !clean.isEmpty else { return }
        let typed = clean.replacingOccurrences(of: "\n", with: "\r")
        if terminal.buffers[id]?.bracketedPaste == true {
            typeInTerminal("\u{1B}[200~\(typed)\u{1B}[201~", id)
        } else if clean.contains("\n") {
            terminal.pasting = clean
        } else {
            typeInTerminal(typed, id)
        }
    }
}
