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
    var router = WatchRouter(); let r = Recorder()
    router.frame(1, "snapshot")
    router.frame(1, "patch1")
    router.register(1, r.handler)
    router.frame(1, "patch2")
    check(r.events == ["frame:snapshot", "frame:patch1", "frame:patch2"], "early frames replayed in order: \(r.events)")
    check(router.pendingRids == 0, "buffer emptied after register")
}

// Registered first: frames go straight through.
do {
    var router = WatchRouter(); let r = Recorder()
    router.register(2, r.handler)
    router.frame(2, "a")
    router.closed(2, nil)
    router.frame(2, "late")
    check(r.events == ["frame:a", "closed:closed"], "direct delivery then close, late frame dropped: \(r.events)")
    check(router.pendingRids == 0, "nothing buffered after close")
}

// A close that beats the registration is replayed and the handler is not kept.
do {
    var router = WatchRouter(); let r = Recorder()
    router.frame(3, "snapshot")
    router.closed(3, "gone")
    router.register(3, r.handler)
    router.frame(3, "late")
    check(r.events == ["frame:snapshot", "closed:gone"], "early close replayed: \(r.events)")
    check(router.pendingRids == 0, "late frame after replayed close is not buffered")
}

// Frames for a stopped watch are dropped, not buffered forever.
do {
    var router = WatchRouter(); let r = Recorder()
    router.register(4, r.handler)
    router.stop(4)
    router.frame(4, "late")
    check(r.events.isEmpty, "stopped watch gets nothing: \(r.events)")
    check(router.pendingRids == 0, "stopped rid not buffered")
}

// Two watches resolve out of order: each still gets its own frames.
do {
    var router = WatchRouter(); let a = Recorder(); let b = Recorder()
    router.frame(5, "a-snap"); router.frame(6, "b-snap")
    router.register(6, b.handler)
    router.register(5, a.handler)
    check(a.events == ["frame:a-snap"] && b.events == ["frame:b-snap"], "per-rid buffers: \(a.events) \(b.events)")
}

// Overflow before registration becomes a close, so the chat re-watches instead of applying a gap.
do {
    var router = WatchRouter(); let r = Recorder()
    for i in 0...WatchRouter.maxPendingFrames { router.frame(7, "f\(i)") }
    router.register(7, r.handler)
    check(r.events.count == 1 && r.events[0].hasPrefix("closed:"), "overflow turns into a close: \(r.events.prefix(3))")
}

// reset() (disconnect) drops handlers and buffers.
do {
    var router = WatchRouter(); let r = Recorder()
    router.register(8, r.handler); router.frame(9, "x")
    router.reset()
    router.frame(8, "after")
    check(r.events.isEmpty, "no delivery after reset")
}

// The cookie is only returned for the origin that issued it.
check(CookieScope.value(stored: "s", storedOrigin: "https://zptah.app", for: "https://zptah.app") == "s", "same origin")
check(CookieScope.value(stored: "s", storedOrigin: "https://zptah.app", for: "https://evil.example") == nil, "other origin")
check(CookieScope.value(stored: "s", storedOrigin: nil, for: "https://zptah.app") == nil, "no recorded origin")
check(CookieScope.value(stored: "", storedOrigin: "https://zptah.app", for: "https://zptah.app") == nil, "empty cookie")
check(CookieScope.value(stored: nil, storedOrigin: "https://zptah.app", for: "https://zptah.app") == nil, "no cookie")

print("\(count - failures)/\(count) checks passed")
exit(failures == 0 ? 0 : 1)
