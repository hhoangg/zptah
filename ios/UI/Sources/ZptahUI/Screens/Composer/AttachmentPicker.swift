import AVFoundation
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// The sources of a file: the photo library, the camera and Files.
enum AttachmentSource: Identifiable { case photos, camera, files; var id: Self { self } }

extension View {
    func attachmentPicker(_ source: Binding<AttachmentSource?>, chat: ChatStore) -> some View {
        modifier(AttachmentPicker(source: source, chat: chat))
    }
}

private struct AttachmentPicker: ViewModifier {
    @Binding var source: AttachmentSource?
    let chat: ChatStore
    @State private var picked: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        content
            .photosPicker(isPresented: showing(.photos), selection: $picked, maxSelectionCount: AttachmentRules.maxFiles, matching: .images)
            .onChange(of: picked) { _, items in
                guard !items.isEmpty else { return }
                picked = []
                Task { await take(items) }
            }
            .fileImporter(isPresented: showing(.files), allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                if case .success(let urls) = result { take(urls) }
            }
            .fullScreenCover(isPresented: showing(.camera)) {
                Camera { image in
                    source = nil
                    if let image { add([Self.photo(image, name: "photo")]) }
                }
                .ignoresSafeArea()
            }
    }

    private func showing(_ kind: AttachmentSource) -> Binding<Bool> {
        Binding(get: { source == kind }, set: { if !$0, source == kind { source = nil } })
    }

    private func add(_ files: [(file: ComposerAttachment, scaled: Bool)]) {
        chat.add(files.map(\.file))
        chat.info = files.contains { $0.scaled } ? "Photo scaled to \(Int(AttachmentRules.maxImageSide)) px" : nil
        chat.wantsKeyboard = true
    }

    private func take(_ items: [PhotosPickerItem]) async {
        var files: [(ComposerAttachment, Bool)] = []
        for (index, item) in items.enumerated() {
            guard let data = try? await item.loadTransferable(type: Data.self), let image = UIImage(data: data) else {
                chat.note(ComposerNotice(kind: .unreadable, title: "A photo could not be read", message: "Choose it again."))
                continue
            }
            let type = item.supportedContentTypes.first
            let name = "photo-\(chat.attachments.count + index + 1)"
            let pixels = max(image.size.width, image.size.height) * image.scale
            if pixels <= AttachmentRules.maxImageSide, data.count <= AttachmentRules.maxAsIsBytes, let type, [.png, .jpeg, .gif, .webP].contains(type), let mime = type.preferredMIMEType {
                files.append((ComposerAttachment(name: "\(name).\(type.preferredFilenameExtension ?? "jpg")", mimeType: mime, data: data), false))
            } else {
                files.append(Self.photo(image, name: name))
            }
        }
        add(files)
    }

    private func take(_ urls: [URL]) {
        var files: [(ComposerAttachment, Bool)] = []
        for url in urls {
            let access = url.startAccessingSecurityScopedResource()
            defer { if access { url.stopAccessingSecurityScopedResource() } }
            // The size is checked before the file is read, so a huge one is never loaded.
            let size = (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0
            if size > AttachmentRules.maxEncodedBytes / 4 * 3 {
                chat.note(ComposerNotice(kind: .tooLarge, title: "\(url.lastPathComponent) is too large", message: "One message can carry about 6 MB."))
                continue
            }
            guard let data = try? Data(contentsOf: url) else {
                chat.note(ComposerNotice(kind: .unreadable, title: "\(url.lastPathComponent) could not be read", message: "Choose it again."))
                continue
            }
            let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
            files.append((ComposerAttachment(name: url.lastPathComponent, mimeType: mime, data: data), false))
        }
        let early = chat.notices
        add(files)
        chat.notices = early + chat.notices
    }

    /// A picture at most 2048 px on its longer side, as JPEG.
    private static func photo(_ image: UIImage, name: String) -> (file: ComposerAttachment, scaled: Bool) {
        let width = image.size.width * image.scale
        let height = image.size.height * image.scale
        let size = AttachmentRules.scaled(width: width, height: height)
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        let target = CGSize(width: size.width, height: size.height)
        let data = UIGraphicsImageRenderer(size: target, format: format).jpegData(withCompressionQuality: 0.85) { _ in
            image.draw(in: CGRect(origin: .zero, size: target))
        }
        return (ComposerAttachment(name: "\(name).jpg", mimeType: "image/jpeg", data: data), size.width < width.rounded())
    }
}

private struct Camera: UIViewControllerRepresentable {
    let done: (UIImage?) -> Void

    static var isAvailable: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let picker = UIImagePickerController()
        picker.sourceType = Self.isAvailable ? .camera : .photoLibrary
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ controller: UIImagePickerController, context: Context) {}

    func makeCoordinator() -> Coordinator { Coordinator(done: done) }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        let done: (UIImage?) -> Void
        init(done: @escaping (UIImage?) -> Void) { self.done = done }
        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) { done(info[.originalImage] as? UIImage) }
        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { done(nil) }
    }
}

/// Whether a camera can be offered, and whether it may be used.
enum CameraAccess {
    @MainActor static var exists: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }
    static func allowed() async -> Bool { await AVCaptureDevice.requestAccess(for: .video) }
}
