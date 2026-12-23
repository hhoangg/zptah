// Tests for App/Sources/LinkRouting.swift. Run: ios/scripts/test-swift.sh
import Foundation

var failures = 0
var count = 0
func check(_ condition: Bool, _ what: String, line: Int = #line) {
    count += 1
    if !condition { failures += 1; print("FAIL line \(line): \(what)") }
}

final class Recorder {
    var events: [String] = []
    var handler: WatchRouter.Handler {
        { frame, error in
            if let frame { self.events.append("frame:\(frame)") } else { self.events.append("closed:\(error ?? "nil")") }
        }
    }
}

// The snapshot arrives before `link.watch` returned and the handler was registered: it is replayed, in order.
do {
    let router = WatchRouter(); let r = Recorder()
    router.frame(1, "snapshot")
    router.frame(1, "patch1")
    router.register(1, r.handler)
    router.frame(1, "patch2")
    check(r.events == ["frame:snapshot", "frame:patch1", "frame:patch2"], "early frames replayed in order: \(r.events)")
    check(router.pendingRids == 0, "buffer emptied after register")
}

// Registered first: frames go straight through.
do {
    let router = WatchRouter(); let r = Recorder()
    router.register(2, r.handler)
    router.frame(2, "a")
    router.closed(2, nil)
    router.frame(2, "late")
    check(r.events == ["frame:a", "closed:closed"], "direct delivery then close, late frame dropped: \(r.events)")
    check(router.pendingRids == 0, "nothing buffered after close")
}

// A close that beats the registration is replayed and the handler is not kept.
do {
    let router = WatchRouter(); let r = Recorder()
    router.frame(3, "snapshot")
    router.closed(3, "gone")
    router.register(3, r.handler)
    router.frame(3, "late")
    check(r.events == ["frame:snapshot", "closed:gone"], "early close replayed: \(r.events)")
    check(router.pendingRids == 0, "late frame after replayed close is not buffered")
}

// Frames for a stopped watch are dropped, not buffered forever.
do {
    let router = WatchRouter(); let r = Recorder()
    router.register(4, r.handler)
    router.stop(4)
    router.frame(4, "late")
    check(r.events.isEmpty, "stopped watch gets nothing: \(r.events)")
    check(router.pendingRids == 0, "stopped rid not buffered")
}

// Two watches resolve out of order: each still gets its own frames.
do {
    let router = WatchRouter(); let a = Recorder(); let b = Recorder()
    router.frame(5, "a-snap"); router.frame(6, "b-snap")
    router.register(6, b.handler)
    router.register(5, a.handler)
    check(a.events == ["frame:a-snap"] && b.events == ["frame:b-snap"], "per-rid buffers: \(a.events) \(b.events)")
}

// Overflow before registration becomes a close, so the chat re-watches instead of applying a gap.
do {
    let router = WatchRouter(); let r = Recorder()
    for i in 0...WatchRouter.maxPendingFrames { router.frame(7, "f\(i)") }
    router.register(7, r.handler)
    check(r.events.count == 1 && r.events[0].hasPrefix("closed:"), "overflow turns into a close: \(r.events.prefix(3))")
}

// reset() (disconnect) drops handlers and buffers.
do {
    let router = WatchRouter(); let r = Recorder()
    router.register(8, r.handler); router.frame(9, "x")
    router.reset()
    router.frame(8, "after")
    check(r.events.isEmpty, "no delivery after reset")
}

// Reconnect: the old watch is closed, the reopened one has a new rid (the core never reuses one), and its
// snapshot and early close that beat `register` are both delivered.
do {
    let router = WatchRouter(); let old = Recorder(); let new = Recorder()
    router.register(10, old.handler)
    router.closed(10, "The connection to the desktop ended")
    router.frame(11, "snapshot")
    router.closed(11, "gone")
    router.register(11, new.handler)
    check(new.events == ["frame:snapshot", "closed:gone"], "reopened watch gets both: \(new.events)")
}

// A handler that stops its watch from inside a callback (a bad patch) gets nothing more, live or replayed.
do {
    let router = WatchRouter(); var seen: [String] = []
    router.frame(12, "bad"); router.frame(12, "next")
    router.register(12) { frame, _ in seen.append(frame ?? "closed"); router.stop(12) }
    router.register(13) { frame, _ in seen.append(frame ?? "closed"); router.stop(13) }
    router.frame(13, "bad13"); router.frame(13, "next13"); router.frame(12, "late")
    check(seen == ["bad", "bad13"], "stopped from inside the handler: \(seen)")
    check(router.pendingRids == 0, "nothing buffered for a stopped watch")
}

// Notifications never allow: Open and Deny only, and only Deny answers.
check(NotificationPolicy.approvalActions == ["OPEN", "DENY"], "approval actions")
check(NotificationPolicy.answersDeny("DENY"), "deny answers")
for action in ["ALLOW_ONCE", "ALLOW", "OPEN", "com.apple.UNNotificationDefaultActionIdentifier"] {
    check(!NotificationPolicy.answersDeny(action), "\(action) does not answer")
}

// Set-Cookie parsing: a comma inside Expires does not split a cookie.
let header = "other=1; Expires=Wed, 21 Oct 2026 07:28:00 GMT, __Host-mc_session=abc; Path=/; Expires=Thu, 22 Oct 2026 07:28:00 GMT"
check(CookieScope.update(fromSetCookie: header, name: "__Host-mc_session") == "abc", "folded cookies")
check(CookieScope.update(fromSetCookie: "__Host-mc_session=; Max-Age=0", name: "__Host-mc_session") == "", "cleared")
check(CookieScope.update(fromSetCookie: "__Host-mc_session=x; Max-Age=0; Secure", name: "__Host-mc_session") == "", "max-age=0")
check(CookieScope.update(fromSetCookie: "__Host-mc_session=x; Max-Age=0600", name: "__Host-mc_session") == "x", "max-age=0600 keeps")
check(CookieScope.update(fromSetCookie: "other=1", name: "__Host-mc_session") == nil, "not mentioned")

// The cookie is only returned for the origin that issued it.
check(CookieScope.value(stored: "s", storedOrigin: "https://zptah.app", for: "https://zptah.app") == "s", "same origin")
check(CookieScope.value(stored: "s", storedOrigin: "https://zptah.app", for: "https://evil.example") == nil, "other origin")
check(CookieScope.value(stored: "s", storedOrigin: nil, for: "https://zptah.app") == nil, "no recorded origin")
check(CookieScope.value(stored: "", storedOrigin: "https://zptah.app", for: "https://zptah.app") == nil, "empty cookie")
check(CookieScope.value(stored: nil, storedOrigin: "https://zptah.app", for: "https://zptah.app") == nil, "no cookie")

// The check-code link: this server, this computer, the whole fingerprint, nothing else.
let fp = String(repeating: "ab", count: 32)
func verify(_ link: String) -> String? { VerifyLink.fingerprint(link, server: "https://zptah.app", desktopId: "d1") }
check(verify("https://zptah.app/desktops/d1/verify#fp=\(fp)") == fp, "a verify link")
check(verify(" https://zptah.app/desktops/d1/verify#fp=\(fp.uppercased()) ") == fp, "spaces and capitals")
check(verify("https://evil.example/desktops/d1/verify#fp=\(fp)") == nil, "another server")
check(verify("http://zptah.app/desktops/d1/verify#fp=\(fp)") == nil, "plain http")
check(verify("https://zptah.app:8443/desktops/d1/verify#fp=\(fp)") == nil, "another port")
check(verify("https://zptah.app@evil.example/desktops/d1/verify#fp=\(fp)") == nil, "user in the address")
check(verify("https://zptah.app/desktops/d2/verify#fp=\(fp)") == nil, "another computer")
check(verify("https://zptah.app/desktops/d1/verify#fp=\(fp.dropLast())") == nil, "short fingerprint")
check(verify("https://zptah.app/desktops/d1/verify?fp=\(fp)") == nil, "not in the fragment")
check(verify(fp) == nil, "a bare fingerprint")

print("\(count - failures)/\(count) checks passed")
exit(failures == 0 ? 0 : 1)
