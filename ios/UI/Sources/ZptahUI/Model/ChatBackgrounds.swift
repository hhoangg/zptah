import Foundation
import Observation
import UIKit

/// The photo behind the chats of a project, kept on this phone only (S218). It belongs to the account: signing out
/// removes it (`clear`).
@MainActor
@Observable
public final class ChatBackgrounds {
    public static let shared = ChatBackgrounds(folder: FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first?.appendingPathComponent("chat-backgrounds", isDirectory: true))

    /// `nil` keeps the photos in memory only (samples and tests).
    @ObservationIgnored public var folder: URL? { didSet { loaded = [:]; changes += 1 } }
    @ObservationIgnored private var loaded: [String: UIImage?] = [:]
    private var changes = 0
    public private(set) var opacity: Double

    public init(folder: URL?) {
        self.folder = folder
        opacity = UserDefaults.standard.object(forKey: "zptah.backgroundOpacity") as? Double ?? 0.4
    }

    public func setOpacity(_ value: Double) {
        opacity = min(1, max(0.05, value))
        if folder != nil { UserDefaults.standard.set(opacity, forKey: "zptah.backgroundOpacity") }
    }

    private func file(_ project: String) -> URL? {
        folder?.appendingPathComponent(Data(project.utf8).base64EncodedString().replacingOccurrences(of: "/", with: "_"))
    }

    public func image(_ project: String) -> UIImage? {
        _ = changes
        if let known = loaded[project] { return known }
        let image = file(project).flatMap { try? Data(contentsOf: $0) }.flatMap(UIImage.init)
        loaded[project] = image
        return image
    }

    /// Scales the photo down and keeps it. `false` when it is not a picture.
    @discardableResult
    public func set(_ data: Data, for project: String) -> Bool {
        guard let image = UIImage(data: data), image.size.width > 0, image.size.height > 0 else { return false }
        let scale = min(1, 1600 / max(image.size.width, image.size.height))
        let size = CGSize(width: image.size.width * scale, height: image.size.height * scale)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let small = UIGraphicsImageRenderer(size: size, format: format).image { _ in image.draw(in: CGRect(origin: .zero, size: size)) }
        if let file = file(project), let folder {
            guard let png = small.pngData() else { return false }
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                try png.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
            } catch { return false }
        }
        loaded[project] = small
        changes += 1
        return true
    }

    public func remove(_ project: String) {
        if let file = file(project) { try? FileManager.default.removeItem(at: file) }
        loaded.updateValue(nil, forKey: project)
        changes += 1
    }

    public func clear() {
        if let folder { try? FileManager.default.removeItem(at: folder) }
        loaded = [:]
        changes += 1
    }
}
