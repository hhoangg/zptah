import Foundation
import UIKit
import ZptahShared
import ZptahUI
import ZptahWire

/// The share sheet's way to the computer: the ticket the app left in the Keychain, the server for the list of
/// computers, and a link of its own to the one chosen.
@MainActor
final class LinkShareBackend: ShareBackend {
    private let tickets: any TicketStore
    private let folder: SharedFolder?
    private let session: URLSession
    /// The account the list was read for. Nothing is sent for another one.
    private var account: ShareTicket?
    private var link: LinkClient?
    private var linkedTo: String?
    private var events: ShareLinkEvents?

    struct Choice: Codable { var computerId: String?; var targets: [String: String] = [:] }
    private static let choiceFile = "share-last.json"

    init(tickets: any TicketStore = KeychainTicketStore(), folder: SharedFolder? = .app) {
        self.tickets = tickets
        self.folder = folder
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.timeoutIntervalForRequest = 15
        session = URLSession(configuration: config)
    }

    /// The ticket as it is now; `signedOut` when it is gone or belongs to another account than the list.
    private func ticket() throws -> ShareTicket {
        guard let ticket = try tickets.read() else { throw ShareError.signedOut }
        if let account, !account.isSameAccount(as: ticket) { throw ShareError.signedOut }
        account = ticket
        return ticket
    }

    func computers() async throws -> [ShareComputer] {
        let ticket = try ticket()
        guard let url = URL(string: ticket.server + "/api/desktops") else { throw ShareError.signedOut }
        var request = URLRequest(url: url)
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("__Host-mc_session=\(ticket.cookie)", forHTTPHeaderField: "Cookie")
        let data: Data
        let response: URLResponse
        do { (data, response) = try await session.data(for: request) } catch { throw ShareError.failed("The server cannot be reached.") }
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 401 { throw ShareError.signedOut }
        guard status == 200, let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { throw ShareError.failed("The server did not answer as expected.") }
        let pinned = Set(ticket.computers.map(\.id))
        return (json["desktops"] as? [[String: Any]] ?? []).compactMap { item in
            guard let id = item["id"] as? String, let name = item["name"] as? String, pinned.contains(id) else { return nil }
            let seen = (item["lastSeenAt"] as? Double).map { Date(timeIntervalSince1970: $0 / 1000) }
            return ShareComputer(id: id, name: name, online: item["online"] as? Bool ?? false, lastSeen: seen,
                                 server: (item["os"] as? String)?.lowercased().hasPrefix("linux") == true)
        }
    }

    var lastChoice: (computerId: String?, targets: [String: String]) {
        let choice = folder?.read(Choice.self, from: Self.choiceFile) ?? Choice()
        return (choice.computerId ?? account?.lastDesktopId, choice.targets)
    }

    func remember(computerId: String, target: String?) {
        var choice = folder?.read(Choice.self, from: Self.choiceFile) ?? Choice()
        choice.computerId = computerId
        if let target { choice.targets[computerId] = target }
        // Not after the account was cleared: the folder went with it.
        guard (try? tickets.read()) != nil else { return }
        try? folder?.write(choice, to: Self.choiceFile)
    }

    func open(_ computerId: String) async throws -> ShareWorkspace {
        let permission = try await connect(computerId)
        guard let link else { throw ShareError.offline }
        let text: String
        do { text = try await link.request(method: "workspace.list", paramsJson: "{}", commandId: nil) } catch { throw ShareError.failed("The computer did not answer.") }
        let workspace = Wire.workspace(Self.object(text))
        return ShareWorkspace(canControl: permission == "control", monos: workspace.monos, sessions: workspace.sessions, projects: workspace.projects)
    }

    /// The permission this phone has there.
    private func connect(_ computerId: String) async throws -> String {
        close()
        let ticket = try ticket()
        guard let computer = ticket.computers.first(where: { $0.id == computerId }) else { throw ShareError.revoked }
        let events = ShareLinkEvents()
        let link = try LinkClient.connectBeside(config: LinkConfig(
            baseUrl: ticket.server, desktopId: computer.id, deviceId: ticket.deviceId,
            desktopPublicKey: computer.publicKey, devicePrivateKey: ticket.privateKey,
            deviceName: "zptah share", userAgent: "zptah-ios-share (iOS \(UIDevice.current.systemVersion))",
            sessionCookie: ticket.cookie
        ), listener: events)
        self.link = link
        self.events = events
        let permission = try await events.confirmation(timeout: .seconds(15))
        // Another computer was picked while this one was answering.
        guard self.events === events else { throw CancellationError() }
        linkedTo = computerId
        return permission
    }

    func catalog(projectId: String) async throws -> ModelCatalog? {
        guard let link else { return nil }
        let text = try await link.request(method: "models.list", paramsJson: Self.text(["projectId": projectId]), commandId: nil)
        return Wire.catalog(Self.object(text))
    }

    func send(_ request: ShareRequest, commandId: String) async -> ShareOutcome {
        do {
            // Signed out, or another account, since the sheet opened: nothing goes.
            _ = try ticket()
            if linkedTo != request.computerId || events?.isConfirmed != true { _ = try await connect(request.computerId) }
        } catch ShareError.signedOut {
            return .signedOut
        } catch {
            return .notSent
        }
        guard let link else { return .notSent }
        do {
            _ = try await link.request(method: request.method, paramsJson: Self.text(request.params), commandId: commandId)
            return .sent
        } catch LinkError.Desktop(let message, let code, _) {
            return .desktop(code: code, message: message)
        } catch LinkError.NotReady, LinkError.MethodNotAllowed {
            return .notSent
        } catch LinkError.TooLarge {
            return .refused("The message is too large.")
        } catch {
            // The connection ended, or the answer could not be read: it may have arrived.
            return .unknown
        }
    }

    func close() {
        link?.close()
        link = nil
        linkedTo = nil
        events?.end()
        events = nil
    }

    private static func object(_ text: String) -> [String: Any] { (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] ?? [:] }

    /// Sorted keys: the same call is the same text, which the computer compares for a repeated command id.
    private static func text(_ value: Any) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: value, options: .sortedKeys) else { return "{}" }
        return String(decoding: data, as: UTF8.self)
    }
}

/// Waits for the computer to confirm the link. Called on a Rust thread.
final class ShareLinkEvents: LinkListener, @unchecked Sendable {
    private let lock = NSLock()
    private var waiting: CheckedContinuation<String, Error>?
    private var result: Result<String, ShareError>?
    private var confirmed = false

    var isConfirmed: Bool { lock.withLock { confirmed } }

    func confirmation(timeout: Duration) async throws -> String {
        let timer = Task { [weak self] in
            try? await Task.sleep(for: timeout)
            if !Task.isCancelled { self?.settle(.failure(.offline)) }
        }
        defer { timer.cancel() }
        return try await withCheckedThrowingContinuation { continuation in
            lock.withLock {
                if let result { continuation.resume(with: result.mapError { $0 as Error }) } else { waiting = continuation }
            }
        }
    }

    private func settle(_ new: Result<String, ShareError>) {
        lock.withLock {
            guard result == nil else { return }
            result = new
            waiting?.resume(with: new.mapError { $0 as Error })
            waiting = nil
        }
    }

    func end() { settle(.failure(.offline)) }

    func onStatus(status: LinkStatus) {
        switch status {
        case .confirmed(let permission):
            lock.withLock { confirmed = true }
            settle(.success(permission))
        case .offline: settle(.failure(.offline))
        case .needsLogin: settle(.failure(.signedOut))
        case .pending, .stopped: lock.withLock { confirmed = false }; settle(.failure(.revoked))
        case .reconnecting: lock.withLock { confirmed = false }
        case .connecting: break
        }
    }

    func onState(stateJson: String) {}
    func onWatchFrame(rid: UInt32, frameJson: String) {}
    func onWatchClosed(rid: UInt32, error: String?) {}
    func onPresence(online: Bool) { if !online { settle(.failure(.offline)) } }
}
