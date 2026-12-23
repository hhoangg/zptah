import SwiftUI
import WebKit

/// S154 HTML preview and S155, the pictures of the page. Scripts, links and network requests are off.
struct HtmlScreen: View {
    let store: AppStore
    let ref: FileRef
    @State private var page: FileContent?
    @State private var pictures: [String: Picture] = [:]
    @State private var shared: URL?
    @State private var problem: String?
    @State private var showsImages = false
    @State private var fullScreen = false
    @State private var viewed: Viewed?

    enum Picture: Equatable { case loading, ready(Data, size: Int), failed }
    private struct Viewed: Identifiable, Equatable { let id: String; let data: Data }

    var body: some View {
        Page(title: ref.name, subtitle: subtitle, action: shared.map { url in (.download, "Download the page", { ImageScreen.share(url) }) }, scrolls: false) {
            Group {
                if let page {
                    SafeWebView(html: html(page), top: 0)
                } else if let problem {
                    EmptyState(icon: .globe, title: "Can't show this page", message: problem)
                } else {
                    Spinner(size: 28).foregroundStyle(Tone.muted).accessibilityLabel("Loading the page")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .clipShape(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
            .padding(.bottom, 14)
            if let page, !page.assets.isEmpty { bar(page) }
        } footer: {
            Color.clear.frame(height: 33)
        }
        .bottomSheet(isPresented: $showsImages, height: 520) { imagesSheet }
        .fullScreenCover(isPresented: $fullScreen) {
            if let page {
                SafeWebView(html: html(page), top: 0).ignoresSafeArea(edges: .bottom)
                    .overlay(alignment: .topTrailing) { GlassIconButton(icon: .close, label: "Leave full screen") { fullScreen = false }.padding(Metric.margin) }
            }
        }
        .task { await load() }
    }

    private var subtitle: String? {
        let parts = [ref.byline, page.map { Format.bytes($0.size) }].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func load() async {
        guard page == nil else { return }
        do {
            guard let backend = store.transcript else { throw BackendError("No computer is connected") }
            let content = try await backend.file(ref, asset: nil)
            guard content.kind == .html else { throw BackendError("This file is not a web page.") }
            page = content
            shared = ShareFile.url(name: ref.name, data: content.data)
            showsImages = ref.showsImages
            for asset in content.assets { await fetch(asset) }
        } catch { problem = error.localizedDescription }
    }

    private func fetch(_ asset: String) async {
        pictures[asset] = .loading
        do {
            guard let file = try await store.transcript?.file(ref, asset: asset), file.kind == .image else { throw BackendError("Not a picture") }
            pictures[asset] = .ready(file.data, size: file.size)
        } catch { pictures[asset] = .failed }
    }

    /// The page with the pictures that arrived put into it; the rest keep their name, which loads nothing.
    private func html(_ page: FileContent) -> String {
        var text = String(decoding: page.data, as: UTF8.self)
        for (asset, picture) in pictures {
            guard case .ready(let data, _) = picture else { continue }
            let type = asset.hasSuffix(".svg") ? "image/svg+xml" : asset.hasSuffix(".jpg") || asset.hasSuffix(".jpeg") ? "image/jpeg" : "image/png"
            for quote in ["\"", "'"] {
                text = text.replacingOccurrences(of: "src=\(quote)\(asset)\(quote)", with: "src=\(quote)data:\(type);base64,\(data.base64EncodedString())\(quote)")
            }
        }
        return text
    }

    private func ready() -> Int { pictures.values.filter { if case .ready = $0 { true } else { false } }.count }

    private func bar(_ page: FileContent) -> some View {
        Button { showsImages = true } label: {
            HStack(spacing: 0) {
                Icon(.image)
                Spacer(minLength: 8)
                Text("Images (\(page.assets.count))").type(.label)
                Spacer(minLength: 8)
                Text("\(ready()) ready").type(.label, Tone.muted)
                Spacer(minLength: 8)
                Text("Show").type(.label, Tone.accent)
            }
            .padding(.horizontal, 20)
            .frame(minHeight: 52)
            .background(Tone.surface, in: Capsule())
            .contentShape(Capsule())
        }
        .buttonStyle(PressableStyle())
        .accessibilityLabel("\(page.assets.count) images in this page, \(ready()) ready. Show")
    }

    private var imagesSheet: some View {
        SheetScaffold(title: "Images in this page", onDone: { showsImages = false }) {
            VStack(spacing: 14) {
                RowGroup(page?.assets ?? [], id: \.self, fill: Tone.raised) { asset in pictureRow(asset) }
                RowGroup(["copy", "download", "full"], id: \.self, fill: Tone.raised) { action in
                    Button {
                        switch action {
                        case "copy": UIPasteboard.general.string = ref.path; store.toast = "Path copied"; showsImages = false
                        case "download": if let shared { ImageScreen.share(shared) }
                        default:
                            showsImages = false
                            Task { try? await Task.sleep(for: .milliseconds(350)); fullScreen = true }
                        }
                    } label: {
                        ListRow(icon: action == "copy" ? .copy : action == "download" ? .download : .fit, title: action == "copy" ? "Copy path" : action == "download" ? "Download the page" : "Full screen", trailing: .none)
                    }
                    .buttonStyle(RowButtonStyle())
                }
                Text("Scripts, links and network requests are off in this preview.").type(.meta, Tone.muted).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .bottomSheet(item: $viewed, height: { _ in 620 }) { picture in
            SheetScaffold(title: picture.id, onDone: { viewed = nil }) {
                if let image = UIImage(data: picture.data) { Image(uiImage: image).resizable().scaledToFit().accessibilityLabel(picture.id) }
            }
        }
    }

    private func pictureRow(_ asset: String) -> some View {
        let picture = pictures[asset] ?? .loading
        let (note, word): (String, String?) = switch picture {
        case .loading: ("Loading…", nil)
        case .ready(_, let size): (Format.bytes(size), "View")
        case .failed: ("Not loaded", "Retry")
        }
        return Button {
            if case .ready(let data, _) = picture { viewed = Viewed(id: asset, data: data) } else if picture == .failed { Task { await fetch(asset) } }
        } label: {
            ListRow(icon: .image, title: asset, subtitle: note, value: word, valueColor: Tone.accent, iconColor: picture == .failed ? Tone.danger : Tone.text, trailing: .none)
        }
        .buttonStyle(RowButtonStyle())
    }
}

/// A page from the computer: no scripts, no network, no navigation. What the file says is not trusted.
struct SafeWebView: UIViewRepresentable {
    let html: String
    let top: CGFloat

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        configuration.websiteDataStore = .nonPersistent()
        configuration.dataDetectorTypes = []
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = context.coordinator
        view.allowsLinkPreview = false
        view.isOpaque = false
        view.backgroundColor = .clear
        // The page sits in a card below the header: no fade where it starts.
        if #available(iOS 26.0, *) { view.scrollView.topEdgeEffect.isHidden = true; view.scrollView.bottomEdgeEffect.isHidden = true }
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        guard context.coordinator.shown != html else { return }
        context.coordinator.shown = html
        context.coordinator.allowsLoad = true
        view.loadHTMLString(Self.locked(html), baseURL: nil)
    }

    /// The policy goes first, so nothing in the file can come before it: only inline styles and data images load.
    static func locked(_ html: String) -> String {
        "<!doctype html><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">" + html
    }

    final class Coordinator: NSObject, WKNavigationDelegate {
        var shown: String?
        var allowsLoad = false

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            // Only the string the app loads itself; a link, a form or a refresh goes nowhere.
            let ours = allowsLoad && action.navigationType == .other && action.request.url?.absoluteString == "about:blank"
            if ours { allowsLoad = false }
            decisionHandler(ours ? .allow : .cancel)
        }
    }
}
