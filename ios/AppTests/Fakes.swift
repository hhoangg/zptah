import Foundation
import XCTest
@testable import Zptah

/// The Worker, answered by the test: `routes` by "METHOD /path". A held route answers when it is released.
final class FakeServer: URLProtocol {
    struct Answer { var status = 200; var json: [String: Any] = [:] }
    private static let lock = NSLock()
    private static var routes: [String: Answer] = [:]
    private static var held: Set<String> = []
    private static var waiting: [String: [() -> Void]] = [:]
    private static var seen: [(route: String, body: [String: Any], cookie: String?)] = []

    static func reset() { lock.withLock { routes = [:]; held = []; waiting = [:]; seen = [] } }
    static func on(_ route: String, _ status: Int = 200, _ json: [String: Any] = [:]) { lock.withLock { routes[route] = Answer(status: status, json: json) } }
    static func refuse(_ route: String, _ status: Int, _ code: String) { on(route, status, ["error": ["code": code, "message": code]]) }
    static func calls(_ route: String) -> [(route: String, body: [String: Any], cookie: String?)] { lock.withLock { seen.filter { $0.route == route } } }
    static func hold(_ route: String) { lock.withLock { _ = held.insert(route) } }
    static func release(_ route: String) {
        let go = lock.withLock { held.remove(route); return waiting.removeValue(forKey: route) ?? [] }
        go.forEach { $0() }
    }

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}

    override func startLoading() {
        let route = "\(request.httpMethod ?? "GET") \(request.url?.path ?? "")"
        var body: [String: Any] = [:]
        if let stream = request.httpBodyStream {
            stream.open()
            var data = Data(), buffer = [UInt8](repeating: 0, count: 4096)
            while case let count = stream.read(&buffer, maxLength: buffer.count), count > 0 { data.append(contentsOf: buffer[0..<count]) }
            stream.close()
            body = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
        }
        let answer = { [self] in
            let answer = Self.lock.withLock { Self.routes[route] } ?? Answer(status: 599)
            let response = HTTPURLResponse(url: request.url!, statusCode: answer.status, httpVersion: nil, headerFields: nil)!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: (try? JSONSerialization.data(withJSONObject: answer.json)) ?? Data())
            client?.urlProtocolDidFinishLoading(self)
        }
        let now = Self.lock.withLock {
            Self.seen.append((route, body, request.value(forHTTPHeaderField: "Cookie")))
            guard Self.held.contains(route) else { return true }
            Self.waiting[route, default: []].append(answer)
            return false
        }
        if now { answer() }
    }
}

/// A link to a computer that does what the test says.
final class FakeLink: LinkClient, @unchecked Sendable {
    struct Request { let method: String; let params: [String: Any]; let commandId: String? }
    let config: LinkConfig
    let listener: LinkListener
    private let lock = NSLock()
    private static var nextRid: UInt32 = 1
    private var _requests: [Request] = [], _watches: [[String: Any]] = [], _rids: [UInt32] = [], _stopped: [UInt32] = [], _closed = false
    private var answers: [String: Result<String, Error>] = [:]
    private var scripted: [String: [Result<String, Error>]] = [:]
    private var held: Set<String> = []
    private var waiting: [String: [CheckedContinuation<Void, Never>]] = [:]

    init(_ config: LinkConfig, _ listener: LinkListener) {
        self.config = config
        self.listener = listener
        super.init(noPointer: .init())
    }

    required init(unsafeFromRawPointer pointer: UnsafeMutableRawPointer) { fatalError("a fake has no pointer") }

    var watches: [[String: Any]] { lock.withLock { _watches } }
    var rids: [UInt32] { lock.withLock { _rids } }
    var stopped: [UInt32] { lock.withLock { _stopped } }
    var isClosed: Bool { lock.withLock { _closed } }
    func requests(_ method: String) -> [Request] { lock.withLock { _requests.filter { $0.method == method } } }
    func answer(_ method: String, _ result: Result<String, Error>) { lock.withLock { answers[method] = result } }
    /// One answer for each of the next calls, then whatever `answer` set.
    func script(_ method: String, _ results: [Result<String, Error>]) { lock.withLock { scripted[method] = results } }
    /// Calls of `method` get no answer until it is released.
    func hold(_ method: String) { lock.withLock { _ = held.insert(method) } }
    func release(_ method: String) {
        let go = lock.withLock { held.remove(method); return waiting.removeValue(forKey: method) ?? [] }
        go.forEach { $0.resume() }
    }

    override func request(method: String, paramsJson: String, commandId: String?) async throws -> String {
        lock.withLock { _requests.append(Request(method: method, params: JSON.object(paramsJson), commandId: commandId)) }
        await withCheckedContinuation { go in
            let now = lock.withLock {
                guard held.contains(method) else { return true }
                waiting[method, default: []].append(go)
                return false
            }
            if now { go.resume() }
        }
        return try lock.withLock {
            if scripted[method]?.isEmpty == false { return scripted[method]!.removeFirst() }
            return answers[method] ?? .success("{}")
        }.get()
    }
    override func watch(method: String, paramsJson: String) async throws -> UInt32 {
        lock.withLock {
            let rid = Self.nextRid
            Self.nextRid += 1
            _watches.append(JSON.object(paramsJson))
            _rids.append(rid)
            return rid
        }
    }
    override func stopWatch(rid: UInt32) { lock.withLock { _stopped.append(rid) } }
    override func close() { lock.withLock { _closed = true } }
    override func wake() {}
    override func sendPresence(kind: String?, id: String?) {}
}

/// Lets everything that can run go on until `done`. The limit is for a broken build only.
@MainActor
func until(_ what: String, file: StaticString = #filePath, line: UInt = #line, _ done: () -> Bool) async {
    let end = Date().addingTimeInterval(10)
    while !done() {
        if Date() > end { return XCTFail("never: \(what)", file: file, line: line) }
        try? await Task.sleep(nanoseconds: 2_000_000)
    }
}
