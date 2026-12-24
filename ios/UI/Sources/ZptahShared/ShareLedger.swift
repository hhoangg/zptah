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
    struct Entry: Codable { var key: String; var id: String }
    let folder: SharedFolder?

    public init(folder: SharedFolder? = .app) { self.folder = folder }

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
        if let held = entries.first(where: { $0.key == fingerprint }) { return held.id }
        let id = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        entries.append(Entry(key: fingerprint, id: id))
        try? folder?.write(Array(entries.suffix(Self.limit)), to: Self.file)
        return id
    }

    public func confirmed(_ fingerprint: String) {
        guard var entries = folder?.read([Entry].self, from: Self.file) else { return }
        entries.removeAll { $0.key == fingerprint }
        try? folder?.write(entries, to: Self.file)
    }
}
