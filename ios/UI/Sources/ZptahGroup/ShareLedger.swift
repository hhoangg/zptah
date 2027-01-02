import CryptoKit
import Foundation

/// The command id of every share whose answer is not known. The computer keeps a receipt per id, so sending the same
/// thing again under the same id is answered from it and does not run twice. Only hashes are kept, no content.
public protocol ShareLedger: Sendable {
    /// The held id of this very request, or a new one, which is held from now on.
    func commandId(for fingerprint: String) -> String
    /// The computer said it has it.
    func confirmed(_ fingerprint: String)
}

public struct FileShareLedger: ShareLedger {
    static let file = "share-ids.json"
    static let limit = 32
    /// A retry comes soon. Later the same words are a new send, which an old receipt must not answer.
    static let lifetime: TimeInterval = 60 * 60
    struct Entry: Codable { var key: String; var id: String; var at: Date? }
    let folder: SharedFolder?

    let now: @Sendable () -> Date

    public init(folder: SharedFolder? = .app, now: @escaping @Sendable () -> Date = { Date() }) {
        self.folder = folder
        self.now = now
    }

    /// Over the computer, the method and every parameter, attachments included.
    public static func fingerprint(_ parts: [Data]) -> String {
        var hash = SHA256()
        for part in parts {
            // The length keeps two neighbours from reading as one.
            var length = UInt64(part.count).bigEndian
            withUnsafeBytes(of: &length) { hash.update(bufferPointer: $0) }
            hash.update(data: part)
        }
        return hash.finalize().map { String(format: "%02x", $0) }.joined()
    }

    public func commandId(for fingerprint: String) -> String {
        var entries = folder?.read([Entry].self, from: Self.file) ?? []
        let time = now()
        entries.removeAll { $0.at.map { time.timeIntervalSince($0) >= Self.lifetime } ?? true }
        let id = entries.first { $0.key == fingerprint }?.id ?? UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        entries.removeAll { $0.key == fingerprint }
        entries.append(Entry(key: fingerprint, id: id, at: time))
        try? folder?.write(Array(entries.suffix(Self.limit)), to: Self.file)
        return id
    }

    public func confirmed(_ fingerprint: String) {
        guard var entries = folder?.read([Entry].self, from: Self.file) else { return }
        entries.removeAll { $0.key == fingerprint }
        try? folder?.write(entries, to: Self.file)
    }
}
