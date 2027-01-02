import Foundation

/// What part 3.6 asks of the computer.
@MainActor
public protocol MonosBackend: Backend {
    /// Whether this app can ask for a passkey. It cannot without the paid Apple account, so everything that needs one
    /// says where to do it instead.
    var canUsePasskey: Bool { get }
    /// Whether the computer resets a conversation for this phone.
    var offersReset: Bool { get }
    /// The sessions a Mono started, as far as the workspace lists them.
    func sessions(of mono: String) -> [SessionSummary]
    func details(of mono: String) async throws -> MonoDetails
    /// The whole text of the soul, the memory or the playbook. Viewing only.
    func file(_ file: MonoFile, of mono: String) async throws -> String
    func run(action: String, of mono: String) async throws
    func board(of mono: String) async throws -> MonoBoard
    func change(_ change: MonoTaskChange, task: String, of mono: String) async throws -> MonoBoard
    func log(of mono: String, kind: String?, outcome: String?, before: Int?) async throws -> MonoLogPage
    /// The new Mono, with its name, look and projects saved.
    func createMono(name: String, look: MonoLook, projects: [String]) async throws -> ChatRef
    func update(_ change: MonoChange, mono: String) async throws
    func browser(of mono: String) async throws -> MonoBrowser
    func change(_ change: MonoBrowserChange, browserOf mono: String) async throws -> MonoBrowser
    /// Only reachable when `canUsePasskey`.
    func reset(mono: String, deleteFiles: Bool) async throws
    func turnOnFullAccess(mono: String) async throws
}

extension AppStore {
    var monosBackend: (any MonosBackend)? { backend as? any MonosBackend }
}
