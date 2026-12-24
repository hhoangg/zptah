import Foundation

/// The one folder of the app group. Everything in it belongs to the account and goes with it: signing out and
/// `clearAccount()` call `wipe()`.
public struct SharedFolder: Sendable {
    public let url: URL

    public init(url: URL) { self.url = url }

    /// `nil` when the build is not signed for the app group.
    public static var app: SharedFolder? { AppGroup.container.map { SharedFolder(url: $0.appendingPathComponent("zptah", isDirectory: true)) } }

    public func read<T: Decodable>(_ type: T.Type, from name: String) -> T? {
        guard let data = try? Data(contentsOf: url.appendingPathComponent(name)) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    /// Readable after the first unlock, so that a widget can be redrawn while the phone is locked.
    public func write<T: Encodable>(_ value: T, to name: String) throws {
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        var folder = url
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        try JSONEncoder().encode(value).write(to: url.appendingPathComponent(name), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    public func wipe() { try? FileManager.default.removeItem(at: url) }
}
