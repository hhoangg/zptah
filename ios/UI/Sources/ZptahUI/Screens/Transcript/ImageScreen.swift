import SwiftUI

/// S30 Image preview.
struct ImageScreen: View {
    let store: AppStore
    let ref: FileRef
    @State private var image: UIImage?
    @State private var file: FileContent?
    @State private var problem: String?
    @State private var zoom: CGFloat = 1
    @State private var pinched: CGFloat = 1
    @State private var offset: CGSize = .zero
    @State private var dragged: CGSize = .zero

    var body: some View {
        Page(title: HiddenText.name(ref.name), subtitle: subtitle, action: file.map { _ in (.download, "Save the image", { share() }) }, scrolls: false) {
            ZStack {
                if let image {
                    Image(uiImage: image).resizable().scaledToFit()
                        .padding(EdgeInsets(top: 33, leading: 59, bottom: 33, trailing: 59))
                        .scaleEffect(zoom * pinched)
                        .offset(x: offset.width + dragged.width, y: offset.height + dragged.height)
                        .accessibilityLabel(ref.name)
                } else if let problem {
                    EmptyState(icon: .image, title: "Can't show this image", message: problem)
                } else {
                    Spinner(size: 28).foregroundStyle(Tone.muted).accessibilityLabel("Loading the image")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .background(Tone.sheet)
            .clipShape(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
            .gesture(MagnifyGesture().onChanged { pinched = $0.magnification }.onEnded { _ in set(zoom * pinched); pinched = 1 })
            .simultaneousGesture(DragGesture().onChanged { if zoom > 1 { dragged = $0.translation } }.onEnded { _ in
                offset.width += dragged.width; offset.height += dragged.height; dragged = .zero
            })
            .onTapGesture(count: 2) { set(1) }
            .padding(.top, 2)
            .padding(.bottom, 16)
            if image != nil { toolbar }
        } footer: {
            Color.clear.frame(height: 79)
        }
        .task {
            do {
                guard let backend = store.transcript else { throw BackendError("No computer is connected") }
                let content = try await backend.file(ref, asset: nil)
                guard content.kind == .image, let loaded = UIImage(data: content.data) else { throw BackendError("This file is not an image the phone can draw.") }
                file = content
                image = loaded
            } catch { problem = error.localizedDescription }
        }
    }

    private var subtitle: String? { file.map { "\(ref.name) · \(Format.bytes($0.size))" } ?? ref.byline }

    private var toolbar: some View {
        HStack(spacing: 0) {
            tool(.minus, "Zoom out") { set(zoom / 1.5) }
            tool(.add, "Zoom in") { set(zoom * 1.5) }
            Button { set(1) } label: { Text("Fit").type(.label).frame(maxWidth: .infinity, minHeight: 52) }.buttonStyle(PressableStyle())
            Text("\(Int((zoom * pinched * 100).rounded()))%").type(.label, Tone.muted).frame(maxWidth: .infinity)
            if file != nil {
                Button { share() } label: { Icon(.share).frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle()) }
                    .foregroundStyle(Tone.text)
                    .accessibilityLabel("Share the image")
            }
        }
        .background(Tone.surface, in: Capsule())
    }

    private func tool(_ icon: IconName, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Icon(icon).frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle()) }
            .buttonStyle(PressableStyle())
            .accessibilityLabel(label)
    }

    /// Written for the moment of sharing, and removed when the share sheet closes.
    private func share() {
        if let file, let url = ShareFile.url(name: ref.name, data: file.data) { Self.share(url) }
    }

    private func set(_ value: CGFloat) {
        zoom = min(max(value, 1), 8)
        if zoom == 1 { offset = .zero }
    }

    static func share(_ url: URL) {
        let controller = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        var top = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow?.rootViewController }.first
        while let presented = top?.presentedViewController { top = presented }
        controller.completionWithItemsHandler = { _, _, _, _ in ShareFile.remove(url) }
        controller.popoverPresentationController?.sourceView = top?.view
        top?.present(controller, animated: true)
    }
}
