import Foundation
import ZptahUI

/// The terminal of part 4.5. There is no shell behind it: keys are echoed, and every output is made up.
extension SampleBackend: TerminalBackend {
    /// Not on the design's screens, which the pictures are compared with.
    public var listsTerminals: Bool { screen == nil }

    public func terminalFolders(project: String) -> [String] { ["Project root", "src", "tests"] }

    public func openTerminal(project: String, folder: String) async throws -> String {
        let state = store.terminal
        guard state.terminals.filter({ $0.status != .ended }).count < 2 else { throw TerminalRefusal.tooMany }
        let number = (state.terminals.map(\.number).max() ?? 0) + 1
        let id = "sample-terminal-\(number)"
        state.terminals.append(TerminalInfo(id: id, project: project, number: number, note: "Ready"))
        state.output("~/code/\(project)\(folder == "Project root" ? "" : "/" + folder) $ ", of: id)
        return id
    }

    public func type(_ keys: String, in id: String) async {
        let echo = switch keys {
        case "\r": "\r\nThe sample app runs no commands.\r\n~ $ "
        case "\u{7F}": "\u{8}\u{1B}[K"
        default: keys.unicodeScalars.contains { $0.value < 0x20 } ? "" : keys
        }
        store.terminal.output(echo, of: id)
    }

    public func closeTerminal(_ id: String) async throws {}

    static let sampleShell = [
        "~/code/storefront $ npm test", "", "\u{1B}[2m> storefront@2.4.0 test", "> vitest run\u{1B}[0m", "",
        " \u{1B}[32mPASS  session.spec.ts (12)", " PASS  login.spec.ts (31)\u{1B}[0m", "",
        " Tests  43 passed", "\u{1B}[2m Time   24.1s\u{1B}[0m", "",
        "~/code/storefront $ git status -sb", "\u{1B}[34m## fix/login-timeout\u{1B}[0m", " \u{1B}[33mM src/auth/session.ts\u{1B}[0m",
        "\u{1B}[32m?? tests/login.spec.ts\u{1B}[0m", "", "~/code/storefront $ git add . ",
    ].joined(separator: "\r\n")

    /// The states of part 4.5, by design screen.
    func showTerminal(_ screen: String) -> Bool {
        let state = store.terminal
        func page(_ routes: TerminalRoute...) {
            store.tab = .settings
            store.path = routes.map { .terminal($0) }
        }
        let storefront = TerminalInfo(id: "one", project: "storefront", note: "Working · npm test")
        state.terminals = [storefront]
        state.output(Self.sampleShell, of: "one")

        switch screen {
        case "s71": page(.open(project: "storefront"))
        case "s72": page(.screen(id: "one"))
        case "s89":
            state.terminals = [TerminalInfo(id: "one", project: "storefront", status: .ended, note: "Idle for 15 minutes",
                                            reason: "It was idle for 15 minutes, so the computer closed it.")]
            page(.screen(id: "one"))
        case "s204":
            state.terminals.append(TerminalInfo(id: "two", project: "notes-app", number: 2, status: .reconnecting, note: "Lost for 8 s of 30 s"))
            state.terminals.append(TerminalInfo(id: "three", project: "infra", number: 3, status: .ended, note: "Idle for 15 minutes", reason: "It was idle for 15 minutes."))
            store.showsStateGallery = true
            page(.list)
        case "s205":
            state.closing = "one"
            page(.list)
        case "s206": page(.refusals)
        default: return false
        }
        return true
    }
}
