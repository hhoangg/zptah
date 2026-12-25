import Foundation
import Security

// Races of opening, leaving and replacing a computer, and the Keychain rules. Every step that waits is held until the
// test lets it go, so the order is chosen, never timed. Run by ios/scripts/test-swift.sh.

setvbuf(stdout, nil, _IONBF, 0)
// Only for a broken build, where a step is waited for that never comes.
DispatchQueue.global().asyncAfter(deadline: .now() + 30) { print("FAIL a step was never reached"); exit(1) }

var failures = 0, count = 0
func check(_ condition: Bool, _ name: String) {
    count += 1
    if !condition { failures += 1; print("FAIL \(name)") }
}

/// Holds each named step until `release`, and tells when it was reached.
@MainActor
final class Steps {
    private var held: [String: CheckedContinuation<Void, Never>] = [:]
    private var watchers: [String: CheckedContinuation<Void, Never>] = [:]
    var free = false

    func hold(_ name: String) async {
        if free { return }
        await withCheckedContinuation { held[name] = $0; watchers.removeValue(forKey: name)?.resume() }
    }
    func reached(_ name: String) async {
        if held[name] == nil { await withCheckedContinuation { watchers[name] = $0 } }
    }
    func release(_ name: String) async {
        await reached(name)
        held.removeValue(forKey: name)?.resume()
    }
}

/// Lets the tasks that can run go on, until `done` or a limit.
@MainActor
func until(_ done: () -> Bool) async {
    for _ in 0..<1000 where !done() { await Task.yield() }
    await Task.yield()
}

struct Refused: Error {}

@MainActor
final class World {
    let steps = Steps()
    var signedIn = true
    var grants: [String: GrantAnswer] = [:]
    var failing: Set<String> = []
    /// The computers the server's directory does not have.
    var gone: Set<String> = []
    var pins: [String: Data] = [:]
    var keys: [String: Data] = [:]
    var pinError: Error?
    var saveError: Error?
    var opened: [String] = []
    var closed: [String] = []
    var asked: [String] = []
    var tickets: [String: LinkConnection<String>.Ticket] = [:]
    var reports: [String] = []

    lazy var connection = LinkConnection<String>(.init(
        device: {
            await self.steps.hold("device")
            return self.signedIn ? LinkDevice(id: "phone", privateKey: Data([1]), cookie: "c") : nil
        },
        grant: { desktop, _ in
            self.asked.append(desktop)
            await self.steps.hold("grant \(desktop)")
            if self.failing.contains(desktop) { throw Refused() }
            return self.grants[desktop] ?? .granted
        },
        directory: { desktop in
            await self.steps.hold("directory \(desktop)")
            if self.gone.contains(desktop) { throw Refused() }
            return DirectoryKey(publicKey: self.keys[desktop] ?? Data(desktop.utf8), fingerprint: "")
        },
        readPin: { if let error = self.pinError { throw error }; return self.pins[$0] },
        savePin: { if let error = self.saveError { throw error }; self.pins[$0] = $1 },
        checkPin: { key, pinned in pinned == nil ? .new : pinned == key.publicKey ? .match : .changed },
        connect: { desktop, _, _, ticket in self.opened.append(desktop); self.tickets[desktop] = ticket; return desktop },
        close: { self.closed.append($0) }
    ))

    func open(_ desktop: String) -> Task<Void, Never> {
        Task { await self.connection.open(desktop) { self.reports.append("\(desktop) \(Self.name($0))") } }
    }

    static func name(_ outcome: LinkConnection<String>.Outcome) -> String {
        switch outcome {
        case .connected: "connected"
        case .signedOut: "signedOut"
        case .revoked: "revoked"
        case .phoneUnknown: "phoneUnknown"
        case .badDirectory: "badDirectory"
        case .keyChanged: "keyChanged"
        case .failed(let error): "failed \(type(of: error))"
        }
    }
}

// The last computer tapped wins, whichever answers first.
do {
    let world = World()
    let a = world.open("A")
    await world.steps.release("device")
    await world.steps.reached("grant A")
    await world.steps.reached("directory A")
    let b = world.open("B")
    await world.steps.release("device")
    await world.steps.release("grant B")
    await world.steps.release("directory B")
    await b.value
    await world.steps.release("grant A")
    await world.steps.release("directory A")
    await a.value
    check(world.connection.link == "B", "the late answers of A do not replace B: \(world.connection.link ?? "none")")
    check(world.opened == ["B"], "no link to A was made: \(world.opened)")
    check(world.reports == ["B connected"], "A reports nothing over B: \(world.reports)")
    check(world.pins["A"] == nil, "A was not pinned after it was left")
}

// A failure or a revoke of the computer left behind is not shown for the next one.
for revoked in [true, false] {
    let world = World()
    if revoked { world.grants["A"] = .revoked } else { world.failing = ["A"] }
    let a = world.open("A")
    await world.steps.release("device")
    await world.steps.reached("directory A")
    await world.steps.reached("grant A")
    let b = world.open("B")
    await world.steps.reached("device")
    await world.steps.release("grant A")
    await world.steps.release("directory A")
    await a.value
    check(world.reports.isEmpty, "A's end is not B's: \(world.reports)")
    world.steps.free = true
    await world.steps.release("device")
    await b.value
    check(world.reports == ["B connected"], "B connects: \(world.reports)")
}

// Signing out while a computer is being opened: at every step, no link afterwards.
for step in ["device", "grant A", "directory A"] {
    let world = World()
    let a = world.open("A")
    for earlier in ["device", "grant A", "directory A"].prefix(while: { $0 != step }) { await world.steps.release(earlier) }
    await world.steps.reached(step)
    world.connection.close()
    world.steps.free = true
    await world.steps.release(step)
    if step == "grant A" { await world.steps.release("directory A") }
    await a.value
    check(world.connection.link == nil && world.opened.isEmpty && world.reports.isEmpty, "signed out during \(step): \(world.opened) \(world.reports)")
    if step == "device" { check(world.asked.isEmpty, "no access is asked for after leaving") }
}

// Opening another computer closes the link before, and its late events are dropped.
do {
    let world = World()
    world.steps.free = true
    await world.open("A").value
    let old = world.tickets["A"]!
    var status = "A online"
    await world.open("B").value
    check(world.closed == ["A"], "A's link was closed")
    status = "B online"
    world.connection.deliver(old) { status = "revoked" }
    check(status == "B online", "an event of the closed link changes nothing")
    world.connection.deliver(world.tickets["B"]!) { status = "B offline" }
    check(status == "B offline", "an event of the open link arrives")
    world.connection.close()
    world.connection.deliver(world.tickets["B"]!) { status = "late" }
    check(status == "B offline", "nothing arrives after leaving")
}

// The workspace of A never lands under B, and its alerts stop.
do {
    let world = World()
    world.steps.free = true
    await world.open("A").value
    world.steps.free = false
    var shown: [String] = [], posted: [String] = []
    func refresh(_ name: String) -> Task<Void, Error> {
        Task { try await world.connection.refresh(
            load: { link in await world.steps.hold("load"); if world.failing.contains(name) { throw Refused() }; return "\(name) of \(link)" },
            show: { shown.append($0); return ["one", "two"] },
            post: { alert, ticket in
                await world.steps.hold("post")
                if world.connection.isCurrent(ticket) { posted.append(alert) }
            }
        ) }
    }
    let first = refresh("first")
    await world.steps.reached("load")
    world.connection.close()
    await world.steps.release("load")
    try? await first.value
    check(shown.isEmpty, "a list read before the switch is dropped: \(shown)")

    world.steps.free = true
    await world.open("B").value
    world.steps.free = false
    let second = refresh("second")
    await world.steps.release("load")
    await world.steps.reached("post")
    world.connection.close()
    await world.steps.release("post")
    try? await second.value
    check(shown == ["second of B"] && posted.isEmpty, "alerts stop at the switch: \(posted)")

    world.steps.free = true
    await world.open("C").value
    world.steps.free = false
    world.failing = ["third", "fourth"]
    let third = refresh("third")
    await world.steps.reached("load")
    world.connection.close()
    await world.steps.release("load")
    var failed = false
    do { try await third.value } catch { failed = true }
    check(!failed, "a read that failed because the link was closed is not a failure")
    world.steps.free = true
    await world.open("C").value
    do { try await refresh("fourth").value } catch { failed = true }
    check(failed, "a failed read of the open link is one")
}

// Access: taken away by the computer, a phone the server does not know, a computer it does not know.
do {
    let world = World()
    world.steps.free = true
    world.grants = ["A": .revoked, "B": .missing, "C": .missing]
    world.gone = ["C"]
    for desktop in ["A", "B", "C"] { await world.open(desktop).value }
    check(world.reports == ["A revoked", "B phoneUnknown", "C failed Refused"], "who lost what: \(world.reports)")
    check(world.opened.isEmpty && world.pins.isEmpty, "no link and no pin without access")
}
check(GrantAnswer(status: 409, code: "conflict") == .revoked, "409 is a revoke")
check(GrantAnswer(status: 409, code: "quota_exceeded") == nil, "a full device list is not")
check(GrantAnswer(status: 404, code: "not_found") == .missing && GrantAnswer(status: 403, code: "forbidden") == .missing, "403 and 404 are a missing entry")
check(GrantAnswer(status: 401, code: "unauthorized") == nil && GrantAnswer(status: 500, code: nil) == nil && GrantAnswer(status: 0, code: nil) == nil, "other failures say nothing about access")

// Pins: a changed key stops, and stays stopped however often it is tried.
do {
    let world = World()
    world.steps.free = true
    await world.open("A").value
    world.keys["A"] = Data("impostor".utf8)
    for _ in 0..<2 { await world.open("A").value }
    check(world.reports == ["A connected", "A keyChanged", "A keyChanged"] && world.connection.link == nil, "a changed key never connects: \(world.reports)")
    check(world.pins["A"] == Data("A".utf8), "the old pin stays")
}

// A pin that cannot be read is not "no pin", and one that cannot be saved is not trusted.
do {
    let world = World()
    world.steps.free = true
    world.pins["A"] = Data("the real key".utf8)
    world.pinError = SecretError(status: errSecInteractionNotAllowed)
    await world.open("A").value
    check(world.reports == ["A failed SecretError"] && world.opened.isEmpty, "unreadable pin: \(world.reports)")
    check(world.pins["A"] == Data("the real key".utf8), "the pin was not replaced")
    world.pinError = nil
    world.saveError = SecretError(status: errSecNotAvailable)
    await world.open("B").value
    check(world.opened.isEmpty && world.reports.last == "B failed SecretError", "unsaved pin: \(world.reports)")
}

// The Keychain: only "not found" means nothing is there.
func read(_ status: OSStatus, _ data: Data?) -> String {
    do { return try PhoneSecrets.found(status, data) == nil ? "nothing" : "data" } catch { return "error" }
}
check(read(errSecItemNotFound, nil) == "nothing", "not found")
check(read(errSecSuccess, Data([1])) == "data", "found")
for status in [errSecInteractionNotAllowed, errSecNotAvailable, errSecAuthFailed, errSecSuccess] {
    check(read(status, nil) == "error", "status \(status) is an error")
}

final class MemoryStore: SecretStore {
    var items: [String: Data] = [:]
    var locked = false, stuck: Set<String> = []
    private func use(_ account: String) throws { if locked || stuck.contains(account) { throw SecretError(status: errSecInteractionNotAllowed) } }
    func read(_ account: String) throws -> Data? { try use(account); return items[account] }
    func write(_ data: Data, for account: String) throws { try use(account); items[account] = data }
    func remove(_ account: String) throws { try use(account); items[account] = nil }
    func accounts() throws -> [String] { try use(""); return Array(items.keys) }
}

do {
    let store = MemoryStore(), secrets = PhoneSecrets(store: store)
    var made: UInt8 = 0
    let create = { () -> Data in made += 1; return Data([made]) }
    check((try? secrets.deviceKey(create: create))?.isNew == true, "the first key is new")
    check((try? secrets.deviceKey(create: create)).map { $0.key == Data([1]) && !$0.isNew } == true, "then it is kept")
    store.locked = true
    check((try? secrets.deviceKey(create: create)) == nil && made == 1, "a locked Keychain does not make a new device")
    store.locked = false

    try? secrets.savePin("d1", Data([7])); try? secrets.savePin("d2", Data([8]))
    store.items[KeychainKey.sessionCookie] = Data("c".utf8)
    try? secrets.dropDeviceKey()
    check((try? secrets.pin("d1")) == Data([7]) && (try? secrets.pin("d2")) == Data([8]), "asking for access again keeps the pins")
    check((try? secrets.deviceKey(create: create)).map { $0.key == Data([2]) && $0.isNew } == true, "with a new key")
    store.stuck = [KeychainKey.devicePrivateKey]
    check((try? secrets.forgetPhone()) == nil && store.items.count == 4, "the pins stay while the device key does")
    store.stuck = []
    try? secrets.forgetPhone()
    check(Array(store.items.keys) == [KeychainKey.sessionCookie], "forgetting takes the device key and every pin: \(store.items.keys)")
}

// A chat's live view comes back with the link, after any time; meanwhile nothing is tried.
do {
    let steps = Steps()
    var confirmed = false, opens = 0
    var pauses = 0
    let reopener = WatchReopener(isConfirmed: { confirmed }, sleep: { await steps.hold("pause"); pauses += 1 }, open: { opens += 1 })
    reopener.linkConfirmed()
    check(opens == 0, "nothing to reopen yet")
    reopener.watchEnded()
    await steps.release("pause")
    await until { pauses >= 1 }
    check(opens == 0, "not without a link")
    // Five minutes or five hours later.
    reopener.linkConfirmed()
    check(opens == 1, "reopened when the link is back")
    reopener.linkConfirmed()
    check(opens == 1, "once")

    // The view ended while the link stayed: after the pause.
    confirmed = true
    reopener.watchEnded()
    check(opens == 1, "not in a tight loop")
    await steps.release("pause")
    await until { opens >= 2 }
    check(opens == 2, "reopened after the pause")

    // The chat was left.
    reopener.watchEnded()
    await steps.reached("pause")
    reopener.cancel()
    reopener.linkConfirmed()
    await steps.release("pause")
    await until { pauses >= 3 }
    check(opens == 2, "a chat that was left stays closed")
}

print("\(count - failures)/\(count) checks passed")
exit(failures == 0 ? 0 : 1)
