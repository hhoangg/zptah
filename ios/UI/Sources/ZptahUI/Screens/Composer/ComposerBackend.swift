import Foundation

/// What part 3.5 asks of the computer.
@MainActor
public protocol ComposerBackend: Backend {
    /// Whether this phone can ask to be allowed to send. Without it the screen only says where to confirm.
    var canRequestControl: Bool { get }
    func requestControl() async throws
    /// Whether "Add to folder" is offered among a session's commands.
    var canAddToFolder: Bool { get }
    /// `throws SendRefused` when the computer said no.
    func send(_ message: OutgoingMessage, to chat: ChatStore) async throws
    /// Fills `chat.catalog`.
    func loadCatalog(_ chat: ChatStore) async throws
    /// Fills `chat.usage`.
    func loadUsage(_ chat: ChatStore) async throws
    func configure(_ change: SessionChange, in chat: ChatStore) async throws
    func commands(for chat: ChatStore) async throws -> [SlashItem]
    /// The words the computer answered with, if any.
    func run(_ command: String, enabled: Bool?, text: String?, in chat: ChatStore) async throws -> String?
    /// A new session that starts from a summary of this one.
    func handoff(_ chat: ChatStore) async throws -> ChatRef
    /// `atReset` waits for the limit to reset; `enabled` false cancels that wait.
    func resumeUsage(_ chat: ChatStore, atReset: Bool, enabled: Bool, wake: Bool) async throws
}

extension AppStore {
    var composer: (any ComposerBackend)? { backend as? any ComposerBackend }
}
