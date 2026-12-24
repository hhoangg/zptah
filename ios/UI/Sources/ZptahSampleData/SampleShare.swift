import SwiftUI
import ZptahShared
import ZptahUI

/// A share sheet's computer that does not exist, for the screenshots of S252 to S267 and the tests.
@MainActor
public final class SampleShareBackend: ShareBackend {
    public var listed: [ShareComputer] = [
        ShareComputer(id: "studio", name: "Studio Mac", online: true),
        ShareComputer(id: "build", name: "build-box", online: true, server: true),
        ShareComputer(id: "travel", name: "Travel laptop", online: false, lastSeen: SampleBackend.now.addingTimeInterval(-7200)),
    ]
    public var signedOut = false
    public var openError: ShareError?
    public var canControl = true
    /// Atlas is at work.
    public var atlasWorks = true
    /// `nil` never answers.
    public var outcome: ShareOutcome? = .sent
    public var target: String? = "mono:sample-pixel"
    public private(set) var sent: [(request: ShareRequest, commandId: String)] = []
    public var lastChoice: (computerId: String?, targets: [String: String]) { ("studio", target.map { ["studio": $0] } ?? [:]) }

    public init() {}

    public func computers() async throws -> [ShareComputer] {
        if signedOut { throw ShareError.signedOut }
        return listed
    }

    public func remember(computerId: String, target: String?) {}

    public func open(_ computerId: String) async throws -> ShareWorkspace {
        if let openError { throw openError }
        let store = SampleBackend().store
        var monos = ["sample-pixel", "sample-atlas"].compactMap { id in store.monos.first { $0.id == id } }
        if monos.count == 2 {
            monos[0].line = "Ready"
            monos[0].activity = .idle
            monos[0].at = SampleBackend.now.addingTimeInterval(-120)
            monos[1].line = atlasWorks ? "Working on the growth report" : "Ready"
            monos[1].activity = atlasWorks ? .working : .idle
            monos[1].at = SampleBackend.now.addingTimeInterval(-120)
        }
        func session(_ id: String, _ title: String, _ project: String, _ status: SessionSummary.Status, _ minutes: Double) -> SessionSummary {
            SessionSummary(id: id, title: title, project: project, place: status == .needsYou ? "needs you" : "", status: status, at: SampleBackend.now.addingTimeInterval(-minutes * 60))
        }
        return ShareWorkspace(canControl: canControl, monos: monos, sessions: [
            session("sample-login", "Fix flaky login test", "storefront", .needsYou, 2),
            session("sample-notes", "Write release notes", "notes-app", .done, 9),
            session("sample-cart", "Rework the empty cart", "storefront", .working, 9),
        ], projects: [ProjectSummary(id: "p-storefront", name: "storefront", branch: "main")])
    }

    public func catalog(projectId: String) async throws -> ModelCatalog? {
        ModelCatalog(models: [.init(id: "sample-model", harness: "claude", name: "Sample model")], harness: "claude", model: "sample-model", access: "auto-accept-edits")
    }

    public func send(_ request: ShareRequest, commandId: String) async -> ShareOutcome {
        sent.append((request, commandId))
        if let outcome { return outcome }
        try? await Task.sleep(for: .seconds(3600))
        return .unknown
    }

    public func close() {}
}

/// Ids of a sample are not kept.
public struct SampleLedger: ShareLedger {
    public init() {}
    public func commandId(for fingerprint: String) -> String { "sample-\(fingerprint.prefix(8))" }
    public func confirmed(_ fingerprint: String) {}
}

/// The design screens of the share sheet, over a page that stands for the app shared from.
public struct SampleShareScreen: View {
    private let screen: String
    @State private var backend = SampleShareBackend()
    @State private var model: ShareModel?

    public init?(screen: String) {
        guard ["s252", "s253", "s254", "s255", "s256", "s257", "s258", "s259", "s260", "s261", "s262", "s263", "s264", "s265", "s266", "s267"].contains(screen) else { return nil }
        self.screen = screen
    }

    private static let bug = "The date picker jumps to 1970 when the field is empty. Steps: open the form, clear the date, press Save."

    public var body: some View {
        ZStack {
            otherApp
            Color.black.opacity(0.6).ignoresSafeArea()
            if screen == "s265" {
                gallery
            } else if let model {
                // The design's panel starts 82 under the top of the screen (62 with the keyboard), the short one 450 high.
                ShareSheetView(model: model, actions: ShareActions(close: {}, openApp: { _ in }), now: SampleBackend.now,
                               top: screen == "s260" ? 15 : 35, focusesNote: screen == "s260")
            }
        }
        .background(Color(hex: 0x141414).ignoresSafeArea())
        .task { await prepare() }
    }

    private var otherApp: some View {
        let image = screen == "s254" || screen == "s255" || screen == "s261"
        return VStack(alignment: .leading, spacing: 16) {
            bar(120, 12)
            if image {
                RoundedRectangle(cornerRadius: 16).fill(Color(hex: 0x232323)).frame(height: 300).padding(.top, 8)
            } else {
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(Array([361, 340, 355, 210, 361, 340, 355, 210, 361, 340, 355, 210].enumerated()), id: \.offset) { bar(CGFloat($0.element), 10) }
                }
                .padding(.top, 8)
            }
            Spacer()
        }
        .padding(.horizontal, 16)
        .padding(.top, 17)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func bar(_ width: CGFloat, _ height: CGFloat) -> some View {
        RoundedRectangle(cornerRadius: height / 2).fill(Color(hex: 0x232323)).frame(width: width, height: height)
    }

    private var gallery: some View {
        GeometryReader { space in
            VStack(spacing: 0) {
                Capsule().fill(Tone.faint).frame(width: 36, height: 5).padding(.top, 9).padding(.bottom, 4)
                ZStack {
                    Text("Send to zptah").type(.headline)
                    HStack { Text("Close").type(.row, Tone.muted); Spacer() }
                }
                .padding(.horizontal, 16)
                .frame(height: 52)
                VStack(alignment: .leading, spacing: 12) {
                    ForEach([ShareNotice.tooMany(chosen: 14), .working("Pixel"), .wake, .notSent, .gone, .noComputer, .unsupported], id: \.self) {
                        ShareNoticeBanner(notice: $0, run: {})
                    }
                    Text("Each one replaces the top of the share screen. What you wrote stays.").type(.meta, Tone.muted)
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                Spacer()
            }
            .frame(height: space.size.height - 35)
            .background(Tone.sheet, in: UnevenRoundedRectangle(topLeadingRadius: 28, topTrailingRadius: 28, style: .continuous))
            .offset(y: 35)
        }
        .ignoresSafeArea(edges: .bottom)
    }

    private func prepare() async {
        guard model == nil, screen != "s265" else { return }
        switch screen {
        case "s253": backend.target = "session:sample-login"
        case "s256": backend.target = "mono:sample-atlas"; backend.atlasWorks = false
        case "s255", "s258", "s259": backend.target = nil
        case "s261": backend.outcome = nil
        case "s263": backend.openError = .offline
        case "s266": backend.signedOut = true
        case "s267": backend.canControl = false
        default: break
        }
        let model = ShareModel(backend: backend, ledger: SampleLedger(), scratch: ShareScratch())
        self.model = model
        let screen = screen
        await model.start { Self.content(screen, into: $0) }
        switch screen {
        case "s253": model.note = "Follow this for the token refresh"
        case "s254": model.note = "The button is cut off"
        case "s255": model.note = "Match these screens"; model.choose(.newSession); await model.choose(project: "p-storefront"); model.page = .main
        case "s256": model.note = "Find the 3 orders without a date"
        case "s257": model.page = .computers
        case "s258": model.page = .targets
        case "s259": model.note = "Find the 3 orders without a date"; model.choose(.newSession); await model.choose(project: "p-storefront")
        case "s260", "s263": model.note = "This also happens on the settings"
        case "s261", "s262": await model.send()
        case "s264": model.note = "The bug shows at 0:12"
        default: break
        }
    }

    /// Files of the right size with nothing in them: the pictures show as their icon, as the design draws them.
    private static func content(_ screen: String, into scratch: ShareScratch) -> SharedContent {
        func file(_ name: String, _ mime: String, _ size: Int, scaled: Int? = nil) -> SharedFile? {
            guard let url = try? scratch.place(name), (try? Data(count: size).write(to: url)) != nil else { return nil }
            return SharedFile(name: name, mimeType: mime, url: url, size: size, scaledTo: scaled)
        }
        var content = SharedContent()
        switch screen {
        case "s253":
            content.link = URL(string: "https://docs.example/auth/sessions")
            content.linkTitle = "How sessions expire"
        case "s254": content.files = [file("screenshot.png", "image/png", 1_200_000, scaled: 2048)].compactMap { $0 }
        case "s255", "s261": content.files = (1...5).compactMap { file("screen-\($0).png", "image/png", 820_000) }
        case "s256", "s259": content.files = [file("orders-march.csv", "text/csv", 820_000)].compactMap { $0 }
        case "s264": content.tooLarge = [SharedFile(name: "screen-recording.mov", mimeType: "video/quicktime", url: nil, size: 48_000_000)]
        default: content.text = bug
        }
        content.chosen = content.files.count
        return content
    }
}
