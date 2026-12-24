import SwiftUI
import ZptahGroup

/// What the share sheet can ask its host to do.
public struct ShareActions {
    /// Closes the sheet.
    public var close: () -> Void
    /// Opens zptah at a deep link; `nil` where the app cannot be opened from here, and then no button asks for it.
    public var openApp: ((URL) -> Void)?

    public init(close: @escaping () -> Void, openApp: ((URL) -> Void)? = nil) {
        self.close = close
        self.openApp = openApp
    }
}

/// The panel of the design: rounded at the top, over what was shared from. S252 to S267.
public struct ShareSheetView: View {
    @Bindable var model: ShareModel
    let actions: ShareActions
    let now: Date
    /// Where the full panel starts, under the top of the space; the short ones are at the bottom.
    let top: CGFloat
    /// Opens with the keyboard on the note (S260).
    let focusesNote: Bool
    /// iOS already draws a sheet around the view (the real extension): the panel fills it.
    let embedded: Bool
    @State private var search = ""
    @FocusState private var noteFocus: Bool
    @FocusState private var searchFocus: Bool

    public init(model: ShareModel, actions: ShareActions, now: Date = Date(), top: CGFloat = 8, focusesNote: Bool = false, embedded: Bool = false) {
        self.model = model
        self.actions = actions
        self.now = now
        self.top = top
        self.focusesNote = focusesNote
        self.embedded = embedded
    }

    public var body: some View {
        GeometryReader { space in
            let short = model.phase == .sent || model.phase == .signedOut
            // The design's short sheet shows 420 of its height above the screen edge.
            let height = embedded ? space.size.height : short ? min(420 - space.safeAreaInsets.bottom, space.size.height - 8) : space.size.height - top
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                VStack(spacing: 0) {
                    Capsule().fill(Tone.faint).frame(width: 36, height: 5).padding(.top, 9).padding(.bottom, 4).accessibilityHidden(true)
                    content(bottom: max(8, 36 - space.safeAreaInsets.bottom))
                }
                .frame(height: max(0, height), alignment: .top)
                .frame(maxWidth: 640)
                .frame(maxWidth: .infinity)
                .background {
                    UnevenRoundedRectangle(topLeadingRadius: Metric.sheetRadius, topTrailingRadius: Metric.sheetRadius, style: .continuous)
                        .fill(Tone.sheet)
                        .ignoresSafeArea(edges: .bottom)
                }
            }
        }
        .background(embedded ? Tone.sheet : Color.clear, ignoresSafeAreaEdges: .all)
        .preferredColorScheme(.dark)
        .tint(Tone.accent)
        .task {
            guard focusesNote else { return }
            try? await Task.sleep(for: .milliseconds(600))
            noteFocus = true
        }
    }

    @ViewBuilder private func content(bottom: CGFloat) -> some View {
        switch model.phase {
        case .signedOut: signedOut
        case .sent: sent
        default:
            switch model.page {
            case .main: main(bottom: bottom)
            case .computers: computers
            case .targets: targets
            case .newSession: newSession(bottom: bottom)
            }
        }
    }

    // MARK: The bar

    private func bar(_ title: String, left: String, leftRun: @escaping () -> Void, right: (title: String, run: () -> Void, enabled: Bool)? = nil) -> some View {
        ZStack {
            Text(title).type(.headline).lineLimit(1).padding(.horizontal, 72).accessibilityAddTraits(.isHeader)
            HStack {
                Button(action: leftRun) { Text(left).type(.row, Tone.muted).touchTarget(height: 21) }.buttonStyle(PressableStyle())
                Spacer()
                if let right {
                    Button(action: right.run) { Text(right.title).type(.button, Tone.accent).touchTarget(height: 20) }
                        .buttonStyle(PressableStyle()).disabled(!right.enabled).opacity(right.enabled ? 1 : 0.4)
                }
            }
        }
        .padding(.horizontal, Metric.margin)
        .frame(minHeight: 52)
    }

    private func cancel() {
        // While it is being sent, cancelling cannot take it back: the sheet says so before it goes.
        if model.phase == .sending { model.stopWaiting() } else { model.cancel(); actions.close() }
    }

    // MARK: The message

    private func main(bottom: CGFloat) -> some View {
        VStack(spacing: 0) {
            bar("Send to zptah", left: model.phase == .unknown ? "Close" : "Cancel", leftRun: cancel,
                right: noteFocus ? ("Send", send, model.canSend) : nil)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    if model.phase == .loading { loading } else {
                        banners
                        preview
                        if !model.computers.isEmpty { if noteFocus { sendToShort } else { sendTo } }
                        // Nothing to read while it goes and nothing was written.
                        if model.phase != .sending || !model.note.isEmpty { noteField }
                        if model.phase == .sending { progress }
                        if let footnote { Text(footnote).type(.meta, Tone.muted).fixedSize(horizontal: false, vertical: true) }
                    }
                }
                .padding(.horizontal, Metric.margin)
                .padding(.top, 8)
                .padding(.bottom, 14)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
            if !noteFocus, let button = footer {
                Button(action: button.run) { Text(button.title) }
                    .buttonStyle(PillButtonStyle(variant: button.primary ? .primary : .secondary, height: 50))
                    .disabled(!button.enabled)
                    .padding(.horizontal, Metric.margin)
                    .padding(.bottom, bottom)
            }
        }
    }

    private var loading: some View {
        HStack(spacing: 12) {
            Spinner().foregroundStyle(Tone.accent)
            Text(model.reading.total > 1 ? "Reading \(min(model.reading.done + 1, model.reading.total)) of \(model.reading.total)" : "Reading…").type(.meta, Tone.soft)
        }
        .frame(maxWidth: .infinity, minHeight: 120)
    }

    private struct Footer {
        var title: String
        var primary = true
        var enabled = true
        var run: () -> Void
    }

    private func send() {
        noteFocus = false
        Task { await model.send() }
    }

    private var footer: Footer? {
        switch model.phase {
        case .loading: return nil
        case .sending: return Footer(title: "Sending…", enabled: false, run: {})
        case .unknown: return Footer(title: "Try again", run: send)
        default: break
        }
        if model.link == .offline, model.computers.count > 1 { return Footer(title: "Choose another computer", primary: false) { model.page = .computers } }
        if model.readOnly {
            return actions.openApp.map { open in Footer(title: "Open zptah") { open(DeepLinks.home) } }
        }
        let text = model.content.tooLarge.isEmpty ? (model.target == .newSession ? "Start session" : "Send") : "Send without the file"
        return Footer(title: text, primary: model.content.tooLarge.isEmpty, enabled: model.canSend, run: send)
    }

    private var footnote: String? {
        if model.phase == .sending { return "Keep this open until it is sent. Stopping cannot take back what already left." }
        if model.phase == .unknown { return "Trying again asks for the same send, so nothing arrives twice." }
        if model.readOnly { return "Give this phone Control on the computer, then share again. You can also pick a computer where this phone has Control." }
        return nil
    }

    /// What stands above the message, most important first.
    private var notices: [ShareNotice] {
        if model.phase == .unknown { return [.unknown(canAsk: model.failure != .notSent)] }
        var list: [ShareNotice] = []
        if model.content.tooMany { list.append(.tooMany(chosen: model.content.chosen)) }
        if !model.content.tooLarge.isEmpty { list.append(.tooLarge(model.content.tooLarge.count)) }
        if model.content.unsupported { list.append(.unsupported) }
        let name = model.computer?.name ?? "The computer"
        switch model.link {
        case .offline: list.append(.offline(name))
        case .revoked: list.append(.revoked)
        case .failed(let message): list.append(.noConnection(message))
        case .none where model.phase == .compose && model.computers.isEmpty: list.append(.noComputer)
        case .open where model.readOnly: list.append(.readOnly(name))
        default:
            if model.targetIsWorking, let target = model.targetName { list.append(.working(target)) }
        }
        switch model.failure {
        case .needsWake: list.append(.wake)
        case .notSent: list.append(.notSent)
        case .gone: list.append(.gone)
        case .readOnly: if !model.readOnly { list.append(.readOnly(name)) }
        case .refused(let message): list.append(.refused(message))
        default: break
        }
        return list
    }

    private func run(_ notice: ShareNotice) -> (() -> Void)? {
        switch notice {
        case .offline, .noConnection: { Task { await model.retry() } }
        case .notSent: send
        case .gone: { model.page = .targets }
        case .wake: { Task { await model.wakeAndSend() } }
        case .noComputer: actions.openApp.map { open in { open(DeepLinks.home) } }
        default: nil
        }
    }

    @ViewBuilder private var banners: some View {
        if !notices.isEmpty {
            VStack(spacing: 12) {
                ForEach(notices, id: \.self) { ShareNoticeBanner(notice: $0, run: run($0)) }
            }
        }
    }

    // MARK: What was shared

    @ViewBuilder private var preview: some View {
        let content = model.content
        ForEach(content.tooLarge) { file in
            card(.warning, file.name, Self.kind(file))
        }
        let images = model.attachments.filter(\.isImage)
        if images.count == model.attachments.count, images.count == 1 {
            VStack(alignment: .leading, spacing: 10) {
                picture(images[0], height: 190)
                Text(Self.imageLine(images[0], scaled: content.files.first?.scaledTo)).type(.meta, Tone.muted)
            }
        } else if images.count == model.attachments.count, images.count > 1 {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8.3) {
                    ForEach(images.prefix(images.count > 4 ? 3 : 4)) { picture($0, height: 84).frame(maxWidth: 84) }
                    if images.count > 4 {
                        Text("+\(images.count - 3)").type(.headline).frame(maxWidth: 84).frame(height: 84)
                            .background(Tone.raised, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                    }
                    Spacer(minLength: 0)
                }
                Text("\(images.count) images · \(Self.size(images.reduce(0) { $0 + $1.data.count })) of 6 MB").type(.meta, Tone.muted)
            }
        } else {
            ForEach(model.attachments) { file in
                card(file.isImage ? .image : .file, file.name, Self.kind(name: file.name, mime: file.mimeType, size: file.data.count))
            }
        }
        if let link = content.link {
            card(.link, content.linkTitle ?? link.host ?? "Link", Self.address(link))
        }
        if let text = content.text {
            VStack(alignment: .leading, spacing: 6) {
                Text(HiddenText.plain(HiddenText.segments(text, max: 600))).type(.body, Tone.text).lineLimit(3)
                Text("Text · \(text.count) characters").type(.meta, Tone.muted)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Tone.raised, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        }
    }

    private func card(_ icon: IconName, _ title: String, _ line: String) -> some View {
        HStack(spacing: 12) {
            Icon(icon).frame(width: 44, height: 44).background(Tone.raised, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            VStack(alignment: .leading, spacing: 1) {
                Text(HiddenText.name(title)).type(.row).lineLimit(1).truncationMode(.middle)
                Text(line).type(.meta, Tone.muted).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(12)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.bannerRadius, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func picture(_ file: ComposerAttachment, height: CGFloat) -> some View {
        RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Tone.raised)
            .frame(maxWidth: .infinity).frame(height: height)
            .overlay {
                if let image = model.thumbnails[file.id] {
                    Image(decorative: image, scale: 1).resizable().scaledToFill()
                } else {
                    Icon(.image, size: height > 100 ? 40 : 26).foregroundStyle(Tone.muted)
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            .accessibilityLabel(file.name)
    }

    static func size(_ bytes: Int) -> String {
        if bytes >= 1_000_000 {
            let tens = (bytes + 50_000) / 100_000
            return tens >= 100 || tens % 10 == 0 ? "\(tens / 10) MB" : "\(tens / 10).\(tens % 10) MB"
        }
        return "\(max(1, (bytes + 500) / 1000)) KB"
    }

    static func kind(name: String, mime: String, size bytes: Int) -> String {
        let ext = (name as NSString).pathExtension.uppercased()
        let kind = mime.hasPrefix("video/") ? "Video" : mime.hasPrefix("audio/") ? "Audio" : mime.hasPrefix("image/") ? "Image" : ext.isEmpty || ext.count > 6 ? "File" : ext
        return "\(kind) · \(size(bytes))"
    }

    static func kind(_ file: SharedFile) -> String { kind(name: file.name, mime: file.mimeType, size: file.size) }

    static func imageLine(_ file: ComposerAttachment, scaled: Int?) -> String {
        "\(HiddenText.name(file.name)) · \(size(file.data.count))" + (scaled.map { ", scaled to \($0) px" } ?? "")
    }

    /// The host and path, without the query, which can hold a token.
    static func address(_ url: URL) -> String { (url.host ?? "") + (url.path == "/" ? "" : url.path) }

    // MARK: Where to

    private var sendTo: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Send to").type(.metaMedium, Tone.muted).padding(.leading, 4)
            VStack(spacing: 0) {
                row(model.link == .offline ? .computerOff : model.computer?.server == true ? .server : .computer, "Computer", model.computer?.name ?? "", color: model.link == .offline ? Tone.danger : Tone.muted) { model.page = .computers }
                Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset)
                targetRow
            }
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .disabled(model.isFrozen)
        }
    }

    /// While the keyboard is up: where it goes, in one row.
    private var sendToShort: some View {
        let value = [model.computer?.name, model.targetName].compactMap { $0 }.joined(separator: ", ")
        return row(.bot, value.isEmpty ? "Choose" : value, "Change") { model.page = model.target == nil ? .targets : .computers }
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            .disabled(model.isFrozen)
    }

    private var targetRow: some View {
        let (icon, title): (IconName, String) = switch model.target {
        case .mono: (.bot, "Mono")
        case .session: (.terminal, "Session")
        case .newSession: (.add, "New session")
        case nil: (.bot, "To")
        }
        let value = model.targetName ?? (model.link == .connecting ? "Connecting…" : model.link == .open ? "Choose" : "")
        return row(icon, title, value) { model.page = .targets }.disabled(model.link != .open)
    }

    private func row(_ icon: IconName, _ title: String, _ value: String, color: Color = Tone.muted, action: @escaping () -> Void) -> some View {
        Button { noteFocus = false; action() } label: { ListRow(icon: icon, title: title, value: value, valueColor: color) }
            .buttonStyle(RowButtonStyle())
    }

    private var noteField: some View {
        VStack(alignment: .leading, spacing: 7) {
            Text(model.target == .newSession ? "First message" : "Note").type(.metaMedium, Tone.muted)
            TextField("", text: $model.note, prompt: Text("Add a note").foregroundStyle(Tone.muted), axis: .vertical)
                .type(.body)
                .lineLimit(1...4)
                .focused($noteFocus)
                .padding(.horizontal, 16)
                .padding(.vertical, 13)
                .frame(minHeight: 50)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous).strokeBorder(noteFocus ? Tone.accent : Tone.border, lineWidth: 1))
                .disabled(model.isFrozen)
                .accessibilityLabel(model.target == .newSession ? "First message" : "Note")
        }
    }

    private var progress: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Sending to \(model.computer?.name ?? "the computer")").type(.meta, Tone.soft)
            // The link does not say how much has gone, so no share or count is claimed.
            SendingBar()
        }
    }

    // MARK: Signed out and sent

    private func hero(_ icon: IconName, color: Color, fill: Color, title: String, message: String) -> some View {
        VStack(spacing: 0) {
            Icon(icon, size: 28).foregroundStyle(color).frame(width: 64, height: 64).background(fill, in: Circle()).padding(.top, 18)
            Text(title).type(.title).multilineTextAlignment(.center).padding(.top, 16).accessibilityAddTraits(.isHeader)
            Text(message).type(.body, Tone.soft).multilineTextAlignment(.center).frame(maxWidth: 290).padding(.top, 10)
        }
    }

    private var signedOut: some View {
        ScrollView {
            VStack(spacing: 10) {
                hero(.keyhole, color: Tone.text, fill: Tone.raised, title: "Sign in to send this", message: "Open zptah and sign in once. Then share it again from here.")
                    .padding(.bottom, 12)
                if let open = actions.openApp {
                    Button("Open zptah") { open(DeepLinks.home) }.buttonStyle(PillButtonStyle(height: 50))
                }
                Button("Cancel") { model.cancel(); actions.close() }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
            .padding(.horizontal, Metric.margin)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    private var sent: some View {
        let target = model.targetName ?? "the computer"
        return ScrollView {
            VStack(spacing: 10) {
                hero(.success, color: Tone.success, fill: Tone.successFill, title: model.target == .newSession ? "Session started" : "Sent to \(target)",
                     message: "\(model.computer?.name ?? "The computer") has it." + (model.wake ? " It goes to the chat when the instance is ready. Check there that it did." : ""))
                    .padding(.bottom, 12)
                Button("Done") { model.cancel(); actions.close() }.buttonStyle(PillButtonStyle(height: 50))
                if let open = actions.openApp, let link = openLink {
                    Button("Open in zptah") { open(link) }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                }
            }
            .padding(.horizontal, Metric.margin)
        }
        .scrollBounceBehavior(.basedOnSize)
    }

    private var openLink: URL? {
        switch model.target {
        case .mono(let id): DeepLinks.mono(id, computer: model.computerId)
        case .session(let id): DeepLinks.session(id, computer: model.computerId)
        case .newSession: DeepLinks.home
        case nil: nil
        }
    }

    // MARK: Choosing

    private var computers: some View {
        VStack(spacing: 0) {
            bar("Computer", left: "Back", leftRun: { model.page = .main })
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    RowGroup(model.computers) { computer in
                        Button {
                            model.page = .main
                            Task { await model.choose(computer: computer.id) }
                        } label: {
                            ListRow(icon: !computer.online ? .computerOff : computer.server ? .server : .computer, title: computer.name, subtitle: subtitle(computer),
                                    iconColor: computer.online ? Tone.text : Tone.muted,
                                    trailing: computer.id == model.computerId ? .check(true) : computer.online ? .chevron : .none)
                        }
                        .buttonStyle(RowButtonStyle())
                        .disabled(!computer.online && computer.id != model.computerId)
                    }
                    Text("Only an online computer can receive what you share. The last one you used is chosen first.").type(.meta, Tone.muted)
                }
                .padding(.horizontal, Metric.margin)
                .padding(.top, 8)
            }
        }
    }

    private func subtitle(_ computer: ShareComputer) -> String {
        if computer.online { return "Online" }
        return computer.lastSeen.map { "Offline, last seen \(Format.age($0, now: now)) ago" } ?? "Offline"
    }

    private func matches(_ text: String) -> Bool { search.isEmpty || text.localizedCaseInsensitiveContains(search) }

    private var targets: some View {
        VStack(spacing: 0) {
            bar("Send to", left: "Back", leftRun: { model.page = .main })
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    SearchField(placeholder: "Search Monos and sessions", text: $search, focus: $searchFocus)
                    if let workspace = model.workspace {
                        if !workspace.projects.isEmpty {
                            Button { model.choose(.newSession) } label: { ListRow(icon: .add, title: "New session", subtitle: "Pick a project and a model") }
                                .buttonStyle(RowButtonStyle())
                                .background(Tone.surface)
                                .clipShape(RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
                        }
                        let monos = workspace.monos.filter { matches($0.name) }
                        if !monos.isEmpty {
                            VStack(alignment: .leading, spacing: 0) {
                                SectionLabel(title: "Monos")
                                RowGroup(monos) { mono in
                                    Button { model.choose(.mono(mono.id)) } label: { MonoRow(mono: mono, now: now) }.buttonStyle(RowButtonStyle())
                                }
                            }
                        }
                        let sessions = workspace.sessions.filter { matches($0.title) || matches($0.project) }
                        if !sessions.isEmpty {
                            VStack(alignment: .leading, spacing: 0) {
                                SectionLabel(title: "Sessions")
                                RowGroup(sessions) { session in
                                    Button { model.choose(.session(session.id)) } label: { SessionRow(session: session, now: now) }.buttonStyle(RowButtonStyle())
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, Metric.margin)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.interactively)
        }
    }

    // MARK: A new session

    private var firstMessageHint: String {
        if model.content.text != nil || model.content.link != nil { return "What you shared goes after it." }
        return switch model.attachments.count {
        case 0: "Required."
        case 1: "Required. The file goes with it."
        default: "Required. The files go with it."
        }
    }

    private func newSession(bottom: CGFloat) -> some View {
        VStack(spacing: 0) {
            bar("New session", left: "Back", leftRun: { model.page = .targets }, right: noteFocus ? ("Start", send, model.canSend) : nil)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    banners
                    preview
                    newSessionRows
                    VStack(alignment: .leading, spacing: 7) {
                        noteField
                        Text(firstMessageHint).type(.meta, Tone.muted)
                    }
                    Text("Access follows the project default. Change it on the session later.").type(.meta, Tone.muted)
                    if model.phase == .sending { progress }
                }
                .padding(.horizontal, Metric.margin)
                .padding(.top, 8)
                .padding(.bottom, 14)
            }
            .scrollDismissesKeyboard(.interactively)
            if !noteFocus, let button = footer {
                Button(action: button.run) { Text(button.title) }
                    .buttonStyle(PillButtonStyle(variant: button.primary ? .primary : .secondary, height: 50))
                    .disabled(!button.enabled)
                    .padding(.horizontal, Metric.margin)
                    .padding(.bottom, bottom)
            }
        }
    }

    /// The agents the computer offered models of.
    private var harnesses: [String] {
        var seen: [String] = []
        for item in model.catalog?.models ?? [] where !seen.contains(item.harness) { seen.append(item.harness) }
        return seen
    }

    private var newSessionRows: some View {
        let catalog = model.catalog
        let agent = model.harness ?? catalog?.harness
        let name = { (id: String) in Agents.all.first { $0.id == id }?.name ?? id }
        return VStack(spacing: 0) {
            menuRow(.folder, "Project", model.project?.name ?? "") {
                ForEach(model.workspace?.projects ?? []) { project in Button(project.name) { Task { await model.choose(project: project.id) } } }
            }
            if let agent {
                divider
                menuRow(.bot, "Agent", name(agent)) {
                    ForEach(harnesses, id: \.self) { harness in Button(name(harness)) { model.harness = harness; model.modelId = nil } }
                }
                divider
                menuRow(.cpu, "Model", catalog?.models.first { $0.id == model.modelId }?.name ?? "Project default") {
                    Button("Project default") { model.modelId = nil }
                    ForEach((catalog?.models ?? []).filter { $0.harness == agent }) { item in Button(item.name) { model.modelId = item.id; model.harness = item.harness } }
                }
            }
            if model.project?.branch != nil {
                divider
                menuRow(.branch, "Run in", model.newWorktree ? "New worktree" : "Project folder") {
                    Button("New worktree") { model.newWorktree = true }
                    Button("Project folder") { model.newWorktree = false }
                }
            }
        }
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        .disabled(model.isFrozen)
    }

    private var divider: some View { Rectangle().fill(Tone.border).frame(height: 1).padding(.leading, Metric.rowInset) }

    private func menuRow<Items: View>(_ icon: IconName, _ title: String, _ value: String, @ViewBuilder items: () -> Items) -> some View {
        Menu { items() } label: { ListRow(icon: icon, title: title, value: value) }.buttonStyle(RowButtonStyle())
    }
}

/// A bar that moves while something goes, with no share of the whole.
private struct SendingBar: View {
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var moved = false

    var body: some View {
        GeometryReader { space in
            Capsule().fill(Tone.accent)
                .frame(width: space.size.width * 0.4)
                .offset(x: moved ? space.size.width * 0.6 : 0)
        }
        .frame(height: 6)
        .background(Tone.raised, in: Capsule())
        .onAppear {
            guard !still else { return }
            withAnimation(.easeInOut(duration: 1).repeatForever(autoreverses: true)) { moved = true }
        }
        .accessibilityHidden(true)
    }
}
