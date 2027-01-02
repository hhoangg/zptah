import Foundation

/// What part 3.4 asks of the computer.
@MainActor
public protocol TranscriptBackend: Backend {
    /// Puts the turns before the first one shown at the top of `chat`.
    func loadOlder(_ chat: ChatStore) async
    func document(_ ref: DocumentRef) async throws -> DocumentContent
    /// The file, or one of the pictures it points at.
    func file(_ ref: FileRef, asset: String?) async throws -> FileContent
    /// A part of a visual was used; the backend replaces the visual's tree in `chat`.
    func dispatch(_ handler: String, _ value: VisualValue, on visual: VisualCard, in chat: ChatStore) async throws
}

extension AppStore {
    var transcript: (any TranscriptBackend)? { backend as? any TranscriptBackend }
}
