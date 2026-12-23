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
/// A class, not a struct: a handler may call back into the router (stop on a bad patch), which for a struct
/// held in a property is a Swift exclusivity crash.
final class WatchRouter {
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

    func register(_ rid: UInt32, _ handler: @escaping Handler) {
        let buffered = pending.removeValue(forKey: rid) ?? []
        for event in buffered {
            switch event {
            case .frame(let json): handler(json, nil)
            case .closed(let error): markEnded(rid); handler(nil, error ?? "closed"); return
            }
            // The handler stopped this watch while replaying.
            if ended.contains(rid) { return }
        }
        handlers[rid] = handler
    }

    func frame(_ rid: UInt32, _ json: String) {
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

    func closed(_ rid: UInt32, _ error: String?) {
        if let handler = handlers.removeValue(forKey: rid) { markEnded(rid); handler(nil, error ?? "closed"); return }
        if let index = ended.firstIndex(of: rid) { ended.remove(at: index); return }
        var events = pending[rid] ?? []
        if case .closed = events.last { return }
        events.append(.closed(error))
        pending[rid] = events
    }

    func stop(_ rid: UInt32) {
        handlers[rid] = nil
        pending[rid] = nil
        markEnded(rid)
    }

    func reset() {
        handlers.removeAll(); pending.removeAll(); ended.removeAll()
    }

    private func markEnded(_ rid: UInt32) {
        guard !ended.contains(rid) else { return }
        ended.append(rid)
        if ended.count > Self.maxEnded { ended.removeFirst(ended.count - Self.maxEnded) }
    }
}

/// What a notification may do with an approval. The desktop sends no risk level, so a notification can never
/// know a request is low risk: it offers Open and Deny, never Allow. Only Deny answers without opening the app,
/// also for an alert an older build (or a later push sender) delivered with an Allow action.
enum NotificationPolicy {
    static let open = "OPEN", deny = "DENY"
    static let approvalActions = [open, deny]
    static func answersDeny(_ actionId: String) -> Bool { actionId == deny }
}

/// The session cookie is stored together with the origin that issued it and is only ever sent back there, so a
/// changed server address can never receive the old server's session.
enum CookieScope {
    static func value(stored: String?, storedOrigin: String?, for origin: String) -> String? {
        guard let stored, !stored.isEmpty, let storedOrigin, storedOrigin == origin else { return nil }
        return stored
    }

    /// The new value of cookie `name` in a `Set-Cookie` header: nil when the header does not mention it, an empty
    /// string when it clears it. Several cookies may be folded into one header with commas; a comma inside a date
    /// (`Expires=Wed, 21 Oct …`) does not start a cookie because no `name=` follows it.
    static func update(fromSetCookie header: String, name: String) -> String? {
        let separated = header.replacingOccurrences(of: ",(?=\\s*[^;,=\\s]+=)", with: "\n", options: .regularExpression)
        var result: String?
        for cookie in separated.split(separator: "\n") {
            let parts = cookie.split(separator: ";").map { $0.trimmingCharacters(in: .whitespaces) }
            guard let pair = parts.first, pair.hasPrefix(name + "=") else { continue }
            let cleared = parts.dropFirst().contains { $0.lowercased() == "max-age=0" }
            result = cleared ? "" : String(pair.dropFirst(name.count + 1))
        }
        return result
    }
}

/// The link the computer shows under "Verify on another device": `<server>/desktops/<id>/verify#fp=<64 hex>`.
/// Only a link of this server, for this computer, with the full fingerprint counts (web VerifyScreen.tsx).
enum VerifyLink {
    static func fingerprint(_ input: String, server: String, desktopId: String) -> String? {
        guard let url = URLComponents(string: input.trimmingCharacters(in: .whitespacesAndNewlines)),
              let base = URLComponents(string: server),
              url.scheme?.lowercased() == base.scheme?.lowercased(), url.host?.lowercased() == base.host?.lowercased(), url.port == base.port,
              url.user == nil, url.password == nil,
              url.path == "/desktops/\(desktopId)/verify" || url.path == "/desktops/\(desktopId)/verify/",
              let fragment = url.fragment, fragment.hasPrefix("fp=") else { return nil }
        let value = fragment.dropFirst(3).lowercased()
        guard value.count == 64, value.allSatisfy({ "0123456789abcdef".contains($0) }) else { return nil }
        return value
    }
}
