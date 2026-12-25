import Foundation

/// Where the screens get their data and send their actions: the only door between the interface and the rest of the app.
///
/// `LinkBackend` (in the app target) talks to the computer through the Rust core. `SampleBackend` (in
/// `ZptahSampleData`, which the released app does not link) invents data. The screens cannot tell them apart.
///
/// A backend writes into `AppStore` and `ChatStore`; the screens only read those and call the methods here.
@MainActor
public protocol Backend: AnyObject {
    /// Loads or reloads the workspace into the store it was given.
    func refresh() async

    /// The chat came on screen: keep `chat` up to date until `close`.
    func open(_ chat: ChatStore)
    func close(_ chat: ChatStore)

    func send(_ text: String, to chat: ChatStore) async throws
    func stop(_ chat: ChatStore) async throws
    func answer(_ request: ApprovalRequest, with answer: ApprovalPolicy.Answer) async throws
    /// `nil` skips the question.
    func answer(_ question: QuestionRequest, in chat: ChatStore, with answer: QuestionAnswer?) async throws

    /// The user wants another computer.
    func switchComputer()
}

/// An error with a sentence the user can read.
public struct BackendError: LocalizedError {
    public let errorDescription: String?
    public init(_ message: String) { errorDescription = message }
}
