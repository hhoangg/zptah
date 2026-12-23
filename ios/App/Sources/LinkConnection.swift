import Foundation

// The order of things when a computer is opened, left or replaced. No UIKit, Keychain or Rust, so
// `ios/scripts/test-swift.sh` can hold every step and let them finish in any order.

/// This phone as the server knows it, and what it needs to connect.
struct LinkDevice {
    let id: String
    let privateKey: Data
    let cookie: String
}

/// A computer's key as the server's directory has it.
struct DirectoryKey {
    let publicKey: Data
    let fingerprint: String
}

/// `check_desktop_pin` of the core.
enum PinVerdict { case new, match, changed, invalid }

/// What the server says to a request for access (`requestOnce` in web/app/src/features/desktops/useLazyGrant.ts).
enum GrantAnswer: Equatable {
    case granted
    /// 409: the computer took this device's access away.
    case revoked
    /// 403 or 404: the server does not know the computer, or does not know this phone.
    case missing

    /// `nil` for a failure that says nothing about access.
    init?(status: Int, code: String?) {
        switch (status, code) {
        case (409, "conflict"): self = .revoked
        case (403, _), (404, _): self = .missing
        default: return nil
        }
    }
}

/// Owns the one link of the app. Everything that waits (the requests before the link, its events, a reload) carries
/// the ticket of the computer it was started for, and is dropped once another one was opened or the link was closed.
@MainActor
final class LinkConnection<Link> {
    struct Ticket: Equatable, Sendable { fileprivate let number: Int }

    struct Steps {
        /// `nil` when there is no session to connect with.
        var device: () async throws -> LinkDevice?
        var grant: (_ desktopId: String, _ device: LinkDevice) async throws -> GrantAnswer
        var directory: (_ desktopId: String) async throws -> DirectoryKey
        var readPin: (_ desktopId: String) throws -> Data?
        var savePin: (_ desktopId: String, _ key: Data) throws -> Void
        var checkPin: (_ key: DirectoryKey, _ pinned: Data?) -> PinVerdict
        var connect: (_ desktopId: String, _ device: LinkDevice, _ key: DirectoryKey, _ ticket: Ticket) throws -> Link
        var close: (Link) -> Void
    }

    enum Outcome {
        case connected, signedOut, revoked, badDirectory
        /// The computer is there and the server does not know this phone: it was forgotten.
        case phoneUnknown
        case keyChanged(pinned: Data?, now: Data)
        case failed(Error)
    }

    private(set) var link: Link?
    private var current = Ticket(number: 0)
    private let steps: Steps

    init(_ steps: Steps) { self.steps = steps }

    func isCurrent(_ ticket: Ticket) -> Bool { ticket == current }

    /// Closes the link, and gives up on one that is still being opened.
    func close() {
        current = Ticket(number: current.number + 1)
        if let link { steps.close(link) }
        link = nil
    }

    /// Replaces the link. `report` is called only if this computer is still the one wanted by then.
    func open(_ desktopId: String, report: (Outcome) -> Void) async {
        close()
        let ticket = current
        let outcome: Outcome
        do { outcome = try await connect(desktopId, ticket) } catch { outcome = .failed(error) }
        if isCurrent(ticket) { report(outcome) }
    }

    /// Runs `change` for an event of the link opened with `ticket`, unless that link is gone.
    func deliver(_ ticket: Ticket, _ change: () -> Void) {
        if isCurrent(ticket) { change() }
    }

    /// Reads from the link, shows the answer and posts what `show` returns; stops as soon as the link is replaced.
    func refresh<Alert>(load: (Link) async throws -> String, show: (String) -> [Alert], post: (Alert, Ticket) async -> Void) async throws {
        guard let link else { return }
        let ticket = current
        let text: String
        do { text = try await load(link) } catch {
            guard isCurrent(ticket) else { return }
            throw error
        }
        guard isCurrent(ticket) else { return }
        for alert in show(text) {
            await post(alert, ticket)
            guard isCurrent(ticket) else { return }
        }
    }

    private func check(_ ticket: Ticket) throws {
        guard isCurrent(ticket) else { throw CancellationError() }
    }

    private func connect(_ desktopId: String, _ ticket: Ticket) async throws -> Outcome {
        guard let device = try await steps.device() else { return .signedOut }
        try check(ticket)
        async let grant = steps.grant(desktopId, device)
        async let directory = steps.directory(desktopId)
        let answer = try await grant
        try check(ticket)
        if answer == .revoked { return .revoked }
        // Throws when it is the computer that is gone.
        let key = try await directory
        try check(ticket)
        if answer == .missing { return .phoneUnknown }
        // Nothing waits from here on, so no other computer can come in between.
        let pinned = try steps.readPin(desktopId)
        switch steps.checkPin(key, pinned) {
        case .new: try steps.savePin(desktopId, key.publicKey)
        case .match: break
        case .changed: return .keyChanged(pinned: pinned, now: key.publicKey)
        case .invalid: return .badDirectory
        }
        link = try steps.connect(desktopId, device, key, ticket)
        return .connected
    }
}

/// When a chat opens its live view again after it ended: at once when the link is confirmed again, however long that
/// takes, and after a pause when the link never went away.
@MainActor
final class WatchReopener {
    private var waiting = false
    private var pause: Task<Void, Never>?
    private let isConfirmed: () -> Bool
    private let sleep: () async -> Void
    private let open: () -> Void

    init(isConfirmed: @escaping () -> Bool, sleep: @escaping () async -> Void = { try? await Task.sleep(nanoseconds: 2_000_000_000) }, open: @escaping () -> Void) {
        self.isConfirmed = isConfirmed
        self.sleep = sleep
        self.open = open
    }

    func watchEnded() {
        waiting = true
        pause?.cancel()
        pause = Task { [weak self, sleep] in
            await sleep()
            guard !Task.isCancelled, let self, self.isConfirmed() else { return }
            self.reopen()
        }
    }

    func linkConfirmed() { reopen() }

    func cancel() {
        waiting = false
        pause?.cancel()
    }

    private func reopen() {
        guard waiting else { return }
        cancel()
        open()
    }
}
