import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// What one message carries, as the computer checks it (`MAX_ATTACHMENTS`, `MAX_MESSAGE` and the relay's 8 MiB).
/// The same numbers as `AttachmentRules` of the composer; a test keeps them equal.
public enum ShareLimits {
    public static let maxFiles = 10
    /// Bytes of the text in UTF-8.
    public static let maxTextBytes = 100_000
    public static let maxEncodedBytes = 8 * 1024 * 1024 - 256 * 1024
    public static let maxImageSide = 2048
    public static let maxImageAsIsBytes = 3 * 512 * 1024
    /// A picture above these is not opened: decoding it could use more memory than an extension has.
    public static let maxImageBytes = 64 * 1024 * 1024
    public static let maxImagePixels = 100_000_000

    public static func encodedSize(_ bytes: Int) -> Int { (bytes + 2) / 3 * 4 }
}

public struct SharedFile: Identifiable, Equatable, Sendable {
    public let id: String
    /// No path, no control or direction characters.
    public let name: String
    public let mimeType: String
    /// The copy in the share folder; `nil` when the file was refused and nothing was kept.
    public let url: URL?
    public let size: Int
    /// What a picture was made smaller to, its longer side.
    public let scaledTo: Int?

    public init(id: String = UUID().uuidString, name: String, mimeType: String, url: URL?, size: Int, scaledTo: Int? = nil) {
        self.id = id
        self.name = name
        self.mimeType = mimeType
        self.url = url
        self.size = size
        self.scaledTo = scaledTo
    }

    public var isImage: Bool { mimeType.hasPrefix("image/") }
}

public struct SharedContent: Equatable, Sendable {
    public var text: String?
    public var link: URL?
    /// What the sharing app calls the link's page.
    public var linkTitle: String?
    public var files: [SharedFile] = []
    /// Over what one message can carry, or a picture too large to open: named, never sent.
    public var tooLarge: [SharedFile] = []
    /// More files were shared than a message carries; how many were chosen.
    public var chosen = 0
    /// A kind that is not text, a link, an image or a file.
    public var unsupported = false

    public init(text: String? = nil, link: URL? = nil, linkTitle: String? = nil, files: [SharedFile] = []) {
        self.text = text
        self.link = link
        self.linkTitle = linkTitle
        self.files = files
    }

    public var tooMany: Bool { chosen > ShareLimits.maxFiles }
    public var isEmpty: Bool { text == nil && link == nil && files.isEmpty }

    /// The message: the note, then what was shared.
    public func message(note: String) -> String {
        [note.trimmingCharacters(in: .whitespacesAndNewlines), text ?? "", link?.absoluteString ?? ""]
            .filter { !$0.isEmpty }.joined(separator: "\n\n")
    }
}

public enum ShareRules {
    /// The last part of a path, without the characters that hide or reorder what a name says.
    public static func fileName(_ raw: String?, fallback: String = "shared-file") -> String {
        let last = (raw ?? "").split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? ""
        let clean = String(String.UnicodeScalarView(last.unicodeScalars.filter { scalar in
            !(scalar.properties.generalCategory == .control || scalar.properties.generalCategory == .format
              || scalar.properties.generalCategory == .lineSeparator || scalar.properties.generalCategory == .paragraphSeparator)
        })).trimmingCharacters(in: CharacterSet.whitespaces.union(CharacterSet(charactersIn: ".")))
        if clean.isEmpty { return fallback }
        guard clean.count > 120 else { return clean }
        let ext = (clean as NSString).pathExtension
        return ext.isEmpty || ext.count > 16 ? String(clean.prefix(120)) : String(clean.prefix(119 - ext.count)) + "." + ext
    }

    /// Only web addresses are links. A file address in a text is text, never a file to read.
    public static func webLink(_ url: URL) -> URL? {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https", url.host?.isEmpty == false else { return nil }
        return url
    }

    /// A file the share sheet handed over may not point into what the app and its extensions keep.
    public static func isReadable(_ url: URL, keptIn private: [URL]) -> Bool {
        guard url.isFileURL else { return false }
        let path = url.resolvingSymlinksInPath().standardizedFileURL.path
        return !`private`.contains { folder in
            let root = folder.resolvingSymlinksInPath().standardizedFileURL.path
            return path == root || path.hasPrefix(root + "/")
        }
    }
}

/// The temporary copies of one share. Gone after sending, cancelling or failing; what an ended extension left behind
/// is removed when the next one starts.
public struct ShareScratch: Sendable {
    public let folder: URL
    private let root: URL

    public init(root: URL = FileManager.default.temporaryDirectory.appendingPathComponent("zptah-share", isDirectory: true)) {
        self.root = root
        folder = root.appendingPathComponent(UUID().uuidString, isDirectory: true)
    }

    public func sweep() { try? FileManager.default.removeItem(at: root) }
    public func remove() { try? FileManager.default.removeItem(at: folder) }

    /// A new place for a copy called `name`, in a folder of its own so that equal names do not collide.
    public func place(_ name: String) throws -> URL {
        let folder = folder.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder.appendingPathComponent(name, isDirectory: false)
    }
}

/// Takes one file into the share folder, after its type and size.
public enum ShareFiles {
    /// `source` is only valid during the call. A refused file is returned without a copy.
    public static func take(_ source: URL, suggestedName: String?, type: UTType?, into scratch: ShareScratch) -> SharedFile? {
        guard source.isFileURL, let values = try? source.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
              values.isRegularFile == true, let size = values.fileSize else { return nil }
        let type = type.flatMap { $0 == .fileURL || $0 == .data || $0 == .item ? nil : $0 } ?? UTType(filenameExtension: source.pathExtension)
        var name = ShareRules.fileName(suggestedName ?? source.lastPathComponent)
        if (name as NSString).pathExtension.isEmpty, let ext = source.pathExtension.isEmpty ? type?.preferredFilenameExtension : source.pathExtension {
            name = ShareRules.fileName("\(name).\(ext)")
        }
        let mime = type?.preferredMIMEType ?? "application/octet-stream"
        if type?.conforms(to: .image) == true, mime != "image/svg+xml" { return image(source, name: name, mime: mime, size: size, into: scratch) }
        guard ShareLimits.encodedSize(size) <= ShareLimits.maxEncodedBytes else { return SharedFile(name: name, mimeType: mime, url: nil, size: size) }
        guard let copy = try? scratch.place(name), (try? FileManager.default.copyItem(at: source, to: copy)) != nil else { return nil }
        return SharedFile(name: name, mimeType: mime, url: copy, size: size)
    }

    /// A small picture in a format every agent reads goes as it is; any other is redrawn at most 2048 px, which
    /// ImageIO does without holding the full picture.
    private static func image(_ source: URL, name: String, mime: String, size: Int, into scratch: ShareScratch) -> SharedFile? {
        let refused = SharedFile(name: name, mimeType: mime, url: nil, size: size)
        guard size <= ShareLimits.maxImageBytes else { return refused }
        guard let image = CGImageSourceCreateWithURL(source as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary),
              let properties = CGImageSourceCopyPropertiesAtIndex(image, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int, let height = properties[kCGImagePropertyPixelHeight] as? Int else { return nil }
        guard width > 0, height > 0, width <= ShareLimits.maxImagePixels / height else { return refused }
        if max(width, height) <= ShareLimits.maxImageSide, size <= ShareLimits.maxImageAsIsBytes,
           ["image/png", "image/jpeg", "image/gif", "image/webp"].contains(mime) {
            guard let copy = try? scratch.place(name), (try? FileManager.default.copyItem(at: source, to: copy)) != nil else { return nil }
            return SharedFile(name: name, mimeType: mime, url: copy, size: size)
        }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: min(ShareLimits.maxImageSide, max(width, height)),
        ]
        guard let small = CGImageSourceCreateThumbnailAtIndex(image, 0, options as CFDictionary) else { return nil }
        let jpegName = ShareRules.fileName((name as NSString).deletingPathExtension + ".jpg")
        guard let copy = try? scratch.place(jpegName),
              let destination = CGImageDestinationCreateWithURL(copy as CFURL, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(destination, small, [kCGImageDestinationLossyCompressionQuality: 0.85] as CFDictionary)
        guard CGImageDestinationFinalize(destination), let written = (try? copy.resourceValues(forKeys: [.fileSizeKey]))?.fileSize else { return nil }
        let scaled = max(width, height) > ShareLimits.maxImageSide ? ShareLimits.maxImageSide : nil
        return SharedFile(name: jpegName, mimeType: "image/jpeg", url: copy, size: written, scaledTo: scaled)
    }
}
