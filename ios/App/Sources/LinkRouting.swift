import Foundation

// Pure logic with no UIKit, Keychain or Rust dependency, so `ios/scripts/test-swift.sh` can compile and test it
// on a Mac without a simulator.

/// Routes watch frames from the Rust core to the chat that asked for them.
///
/// Ordering: the core resolves `link.watch` on the desktop's `WatchAck`, and the first frame (the snapshot)
/// follows the ack at once. Both reach the main actor through separate hops (the `await` resumption and a
/// `Task { @MainActor }` from `LinkEvents`), and nothing orders them. So a frame or close can arrive for a rid
/// whose handler is not registered yet. Those are buffered here and replayed, in order, on `register`.
/// Frames for a rid the app already stopped are dropped.
struct WatchRouter {
    typealias Handler = (_ frame: String?, _ closedError: String?) -> Void

    /// Frames kept per unregistered rid. A snapshot plus a burst of patches fits well within this; past it the
    /// buffer is replaced by a close, so the chat re-watches instead of applying a transcript with a gap.
    static let maxPendingFrames = 256
    /// Stopped rids remembered so their late frames are not buffered forever.
    static let maxEnded = 64

    private enum Event { case frame(String), closed(String?) }

    private var handlers: [UInt32: Handler] = [:]
    private var pending: [UInt32: [Event]] = [:]
    private var ended: [UInt32] = []

    var pendingRids: Int { pending.count }

    mutating func register(_ rid: UInt32, _ handler: @escaping Handler) {
        let buffered = pending.removeValue(forKey: rid) ?? []
        for event in buffered {
            switch event {
            case .frame(let json): handler(json, nil)
            case .closed(let error): handler(nil, error ?? "closed"); markEnded(rid); return
            }
        }
        handlers[rid] = handler
    }

    mutating func frame(_ rid: UInt32, _ json: String) {
        if let handler = handlers[rid] { handler(json, nil); return }
        guard !ended.contains(rid) else { return }
        var events = pending[rid] ?? []
        if case .closed = events.last { return }
        if events.count >= Self.maxPendingFrames {
            events = [.closed("Too many updates before the chat was ready")]
        } else {
            events.append(.frame(json))
        }
        pending[rid] = events
    }

    mutating func closed(_ rid: UInt32, _ error: String?) {
        if let handler = handlers.removeValue(forKey: rid) { markEnded(rid); handler(nil, error ?? "closed"); return }
        if let index = ended.firstIndex(of: rid) { ended.remove(at: index); return }
        var events = pending[rid] ?? []
        if case .closed = events.last { return }
        events.append(.closed(error))
        pending[rid] = events
    }

    mutating func stop(_ rid: UInt32) {
        handlers[rid] = nil
        pending[rid] = nil
        markEnded(rid)
    }

    mutating func reset() {
        handlers.removeAll(); pending.removeAll(); ended.removeAll()
    }

    private mutating func markEnded(_ rid: UInt32) {
        guard !ended.contains(rid) else { return }
        ended.append(rid)
        if ended.count > Self.maxEnded { ended.removeFirst(ended.count - Self.maxEnded) }
    }
}

/// The session cookie is stored together with the origin that issued it and is only ever sent back there, so a
/// changed server address can never receive the old server's session.
enum CookieScope {
    static func value(stored: String?, storedOrigin: String?, for origin: String) -> String? {
        guard let stored, !stored.isEmpty, let storedOrigin, storedOrigin == origin else { return nil }
        return stored
    }
}
