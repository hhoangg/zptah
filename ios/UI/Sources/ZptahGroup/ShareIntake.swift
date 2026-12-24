import Foundation
import UniformTypeIdentifiers

/// Reads what the share sheet hands over. Files are only ever taken from the providers of the sheet, never from a path
/// found in a text.
public enum ShareIntake {
    enum Kind: Equatable { case file, image, link, text, other }

    static func kind(of types: [String]) -> Kind {
        let types = types.compactMap { UTType($0) }
        func has(_ parent: UTType) -> Bool { types.contains { $0.conforms(to: parent) } }
        if has(.fileURL) { return .file }
        if has(.image) { return .image }
        // A web address. `public.file-url` conforms to it too and was taken above.
        if has(.url) { return .link }
        if has(.plainText) { return .text }
        if has(.data) || has(.movie) { return .file }
        return .other
    }

    public static func read(_ items: [NSExtensionItem], scratch: ShareScratch, keptIn private: [URL] = ShareIntake.privateFolders) async -> SharedContent {
        var content = SharedContent()
        let providers = items.flatMap { $0.attachments ?? [] }
        let fileProviders = providers.filter { [.file, .image].contains(kind(of: $0.registeredTypeIdentifiers)) }
        content.chosen = fileProviders.count
        content.linkTitle = items.lazy.compactMap { $0.attributedContentText?.string.trimmingCharacters(in: .whitespacesAndNewlines) }.first { !$0.isEmpty }
        var total = 0
        var taken = 0
        var texts: [String] = []
        for provider in providers {
            switch kind(of: provider.registeredTypeIdentifiers) {
            case .file, .image:
                // Files past the tenth are not even opened.
                guard taken < ShareLimits.maxFiles else { continue }
                taken += 1
                guard let file = await file(provider, scratch: scratch, keptIn: `private`) else { content.unsupported = true; continue }
                if file.url == nil || total + ShareLimits.encodedSize(file.size) > ShareLimits.maxEncodedBytes {
                    if let url = file.url { try? FileManager.default.removeItem(at: url) }
                    content.tooLarge.append(SharedFile(id: file.id, name: file.name, mimeType: file.mimeType, url: nil, size: file.size))
                } else {
                    total += ShareLimits.encodedSize(file.size)
                    content.files.append(file)
                }
            case .link:
                if let url = await object(provider, URL.self), let link = ShareRules.webLink(url) { content.link = content.link ?? link } else { content.unsupported = true }
            case .text:
                if let text = await object(provider, String.self)?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty { texts.append(text) }
            case .other:
                content.unsupported = true
            }
        }
        // Some apps repeat the address as text.
        texts.removeAll { $0 == content.link?.absoluteString }
        let text = texts.joined(separator: "\n\n")
        if text.utf8.count > ShareLimits.maxTextBytes {
            content.tooLarge.append(SharedFile(name: "Text", mimeType: "text/plain", url: nil, size: text.utf8.count))
        } else if !text.isEmpty {
            content.text = text
        }
        return content
    }

    /// What the extension itself keeps: a "file" that points in there is not one the person shared.
    public static var privateFolders: [URL] {
        [AppGroup.container, FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask).first,
         FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first].compactMap { $0 }
    }

    private static func object<T: _ObjectiveCBridgeable>(_ provider: NSItemProvider, _ type: T.Type) async -> T? where T._ObjectiveCType: NSItemProviderReading {
        await withCheckedContinuation { continuation in
            _ = provider.loadObject(ofClass: T.self) { value, _ in continuation.resume(returning: value) }
        }
    }

    private static func file(_ provider: NSItemProvider, scratch: ShareScratch, keptIn private: [URL]) async -> SharedFile? {
        // The most telling type the sheet offers that is not just "this is a file address".
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        let type = types.first { $0 != .fileURL && $0.conforms(to: .data) } ?? types.first { $0 != .fileURL } ?? .data
        let identifier = type == .fileURL ? UTType.data.identifier : type.identifier
        var name = provider.suggestedName
        // A file handed over by its address has no suggested name, and its copy is named after its type.
        if name == nil, types.contains(.fileURL), let address = await object(provider, URL.self), address.isFileURL {
            name = address.lastPathComponent
        }
        return await withCheckedContinuation { continuation in
            _ = provider.loadFileRepresentation(forTypeIdentifier: identifier) { url, _ in
                // The copy the system made is gone when this returns.
                let file = url.flatMap { url in
                    ShareRules.isReadable(url, keptIn: `private`) ? ShareFiles.take(url, suggestedName: name, type: type, into: scratch) : nil
                }
                continuation.resume(returning: file)
            }
        }
    }
}
