import SwiftUI

/// S04 Mono chat. A session opens in the same view (S62).
struct ChatScreen: View {
    let store: AppStore
    @State private var chat: ChatStore
    @State private var atBottom = true
    @FocusState private var typing: Bool
    @State private var adding = false
    @State private var source: AttachmentSource?
    @State private var dictation = Dictation()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private static let bottom = "bottom"

    init(store: AppStore, ref: ChatRef) {
        self.store = store
        _chat = State(initialValue: ChatStore(ref, outbox: store.outbox(for: ref)))
    }

    private var backgroundImage: UIImage? {
        guard acted == nil, chat.unavailable == nil, let session = store.sessions.first(where: { $0.chat == chat.ref }) else { return nil }
        return ChatBackgrounds.shared.image(session.project)
    }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let reason = chat.unavailable { UnavailableBanner(reason: reason) }
                    if chat.isNew, chat.items.isEmpty, chat.ref.kind == .mono, let mono = store.mono(chat.ref.id) {
                        NewMonoChat(mono: mono) { chat.draft = $0; typing = true }
                    }
                    if chat.hasOlder {
                        HStack(spacing: 8) {
                            Spinner(size: 16)
                            Text("Loading earlier messages").type(.meta)
                        }
                        .foregroundStyle(Tone.muted)
                        .frame(maxWidth: .infinity, minHeight: 24)
                        .padding(.bottom, 10)
                        .accessibilityElement(children: .combine)
                        .onAppear { loadOlder(proxy) }
                    }
                    ForEach(Array(chat.items.enumerated()), id: \.element.id) { index, item in
                        VStack(alignment: .leading, spacing: 14) {
                            ChatItemView(item: item, store: store, chat: chat)
                                .opacity(dims(index) ? 0.35 : 1)
                                .allowsHitTesting(acted == nil)
                            if acted == item.id, case .text(let text) = item.content { actions(item.id, text) }
                        }
                        .id(item.id)
                        .padding(.top, isHidden(item) ? 0 : Self.space(before: item.content, after: index > 0 ? chat.items[index - 1].content : nil))
                    }
                    if waitsForTheComputer {
                        RemoteOffCard(computer: store.computer.name) { if let backend = store.backend { Task { await chat.run { try await backend.stop(chat) } } } }
                            .disabled(!store.canAnswerNow)
                            .padding(.top, chat.items.isEmpty ? 0 : 14)
                    }
                    if chat.ref.isChief, chat.unavailable == nil {
                        ChiefChatCards(store: store, name: chat.ref.title).padding(.top, chat.items.isEmpty ? 0 : 10)
                    }
                    if chat.cloud != nil || chat.moveBack != nil || chat.moveAsked || chat.cloudGallery != nil {
                        CloudChatCards(store: store, chat: chat).padding(.top, chat.items.isEmpty ? 0 : 14)
                    }
                    if chat.throttled {
                        Banner(icon: .hourglass, title: "Too many taps at once", subtitle: "Try again in a moment.", style: .warning)
                            .padding(.top, 14)
                            .task { try? await Task.sleep(for: .seconds(6)); if !Task.isCancelled { chat.throttled = false } }
                    }
                    if let info = chat.info { InfoChip(text: info).padding(.top, 12) }
                    if let limit = chat.usageLimit { usageLimit(limit).padding(.top, 10) }
                    if let unsent = chat.unsent {
                        UnsentView(message: unsent, retry: { retry(unsent) }, discard: { chat.unsent = nil }).padding(.top, 12)
                    }
                    if !chat.notices.isEmpty {
                        NoticeList(notices: chat.notices) {
                            if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                        }
                        .padding(.top, chat.items.isEmpty ? 0 : 12)
                    }
                    if readOnly {
                        Banner(icon: .keyhole, title: "This phone can read, not send", subtitle: "Confirm control on \(store.computer.name).", style: .info, iconColor: Tone.text)
                            .padding(.top, 14)
                    }
                    if let chips = chat.chips {
                        FlowRow {
                            if let model = chips.model { Chip(label: model) { chat.sheet = .model } }
                            if let access = chips.access { Chip(label: access) { chat.sheet = .model } }
                            if let context = chips.context { Chip(label: "Context \(context)%") { chat.sheet = .context } }
                        }
                        .padding(.top, 18)
                    }
                    Color.clear.frame(height: 1).id(Self.bottom)
                        .onAppear { atBottom = true }
                        .onDisappear { atBottom = false }
                }
                .frame(maxWidth: 640)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, Metric.margin)
                .padding(.top, 8)
                .padding(.bottom, 16)
                .contentShape(Rectangle())
                .onTapGesture { if acted != nil { chat.sheet = nil } }
            }
            .defaultScrollAnchor(chat.opensAtTop ? .top : .bottom)
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .top, spacing: 0) {
                PageHeader(title: chat.unavailable == nil ? chat.ref.title : "Session", subtitle: chat.unavailable == nil ? headerSubtitle : nil, action: detailsAction)
                    .background { if acted == nil { HeaderFade() } }
                    .opacity(acted == nil ? 1 : 0.35)
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { footer(proxy) }
            .onChange(of: chat.items.count) { before, _ in
                // The end marker says whether the end is on screen; a chat read from its start is left there.
                if atBottom, !(before == 0 && chat.opensAtTop) { scrollToEnd(proxy) }
            }
            // What appears under the last message is brought into view, like a new one.
            .onChange(of: [chat.notices.count, chat.unsent == nil ? 0 : 1, chat.usageLimit == nil ? 0 : 1]) { _, now in
                if atBottom, !chat.opensAtTop, now != [0, 0, 0] { scrollToEnd(proxy) }
            }
            .onChange(of: typing) { if typing, atBottom, !chat.opensAtTop { scrollToEnd(proxy) } }
            .onChange(of: acted) { _, id in if let id { withAnimation(reduceMotion ? nil : .easeOut(duration: 0.2)) { proxy.scrollTo(id) } } }
        }
        .background {
            // The project's photo, on this phone only (S218).
            if let image = backgroundImage {
                GeometryReader { space in
                    Image(uiImage: image).resizable().scaledToFill().frame(width: space.size.width, height: space.size.height).clipped()
                        .opacity(ChatBackgrounds.shared.opacity)
                }
                .ignoresSafeArea()
                .accessibilityHidden(true)
            }
        }
        .background((acted == nil ? Tone.background : Color(hex: 0x0B0B0B)).ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .swipeToGoBack()
        .onAppear {
            chat.reactions = store.marks.reactions(in: chat.ref)
            store.connect(chat, on: .chat(chat.ref))
            takeDraft()
            if store.keyboardChat == chat.ref { store.keyboardChat = nil; chat.wantsKeyboard = true }
        }
        .task(id: chat.wantsKeyboard) {
            guard chat.wantsKeyboard else { return }
            // Focus is taken only once the chat and any sheet over it have settled.
            try? await Task.sleep(for: .milliseconds(450))
            if !Task.isCancelled { typing = true; chat.wantsKeyboard = false }
        }
        .onChange(of: chat.items) { chat.checkOutbox(computer: store.computer.name) }
        .onChange(of: chat.cloud) { chat.checkOutbox(computer: store.computer.name) }
        // The time limits of a message that waits for a start pass without the computer saying anything.
        .task(id: chat.outbox.waking != nil) {
            while !Task.isCancelled, chat.outbox.waking != nil {
                chat.checkOutbox(computer: store.computer.name)
                try? await Task.sleep(for: .seconds(5))
            }
        }
        .onChange(of: chat.draft) { _, text in
            // "/" in an empty box opens the commands, as on the computer.
            if text == "/", store.composer != nil { chat.draft = ""; chat.sheet = .commands }
        }
        .confirmationDialog("Add", isPresented: $adding, titleVisibility: .hidden) {
            Button("Photo library") { source = .photos }
            if CameraAccess.exists { Button("Take a photo") { takePhoto() } }
            Button("Choose a file") { source = .files }
            Button("Skills and commands") { chat.sheet = .commands }
        }
        .attachmentPicker($source, chat: chat)
        // A page opened over the chat leaves it connected; `AppStore` closes it when it leaves the path.
        .onDisappear { if chat.dictation != nil { dictation.stop(chat) } }
        .onChange(of: store.drafts) { takeDraft() }
        .bottomSheet(item: Binding(get: { acted == nil ? chat.sheet : nil }, set: { if acted == nil { chat.sheet = $0 } }), height: ChatSheetView.height) { sheet in
            ChatSheetView(store: store, chat: chat, sheet: sheet) { chat.sheet = nil }
        }
        .environment(\.openURL, OpenURLAction { url in
            open(url)
            return .handled
        })
        .environment(\.linkOpener, open)
    }

    /// An approval waits here and this phone cannot answer it because "Remote approvals" is off on the computer.
    private var waitsForTheComputer: Bool {
        !store.remoteApprovals && (chat.items.contains { if case .approval = $0.content { true } else { false } }
            || store.inbox.contains { item in
                if case .waiting(let waiting) = item { waiting.kind == .approval && waiting.chat.id == chat.ref.id } else { false }
            })
    }

    /// With approvals off the request has no card of its own.
    private func isHidden(_ item: ChatItem) -> Bool {
        if case .approval = item.content { !store.remoteApprovals } else { false }
    }

    /// The message whose actions are open.
    private var acted: String? { if case .actions(let item) = chat.sheet { item } else { nil } }

    private func dims(_ index: Int) -> Bool {
        guard let acted, chat.items[index].id != acted else { return false }
        if index + 1 < chat.items.count, chat.items[index + 1].id == acted, case .speaker = chat.items[index].content { return false }
        return true
    }

    private func actions(_ id: String, _ text: String) -> some View {
        MessageActions(
            text: text, reaction: chat.reactions[id], isMono: chat.ref.kind == .mono,
            onReact: { emoji in
                chat.reactions[id] = chat.reactions[id] == emoji ? nil : emoji
                store.marks.setReactions(chat.reactions, in: chat.ref)
                chat.sheet = nil
            },
            onReply: { chat.replyTo = text; chat.sheet = nil; typing = true },
            onCopy: { UIPasteboard.general.string = text; chat.sheet = nil; store.toast = "Copied" },
            onUnread: { chat.sheet = nil; store.markUnread(chat.ref); store.path.removeAll() }
        )
    }

    private func takeDraft() {
        if let text = store.takeDraft(for: chat.ref) {
            // What is already typed stays.
            chat.draft = chat.draft.isEmpty || chat.draft == text ? text : chat.draft + "\n" + text
            typing = true
        }
    }

    /// A web address asks first. A path opens the file the computer has; anything else does nothing.
    private func open(_ url: URL) {
        let scheme = url.scheme?.lowercased()
        if MarkdownLink.isWeb(url) {
            chat.sheet = .link(url)
        } else if scheme == nil || scheme == "file", !url.path().isEmpty {
            let path = url.path(percentEncoded: false)
            let ref = FileRef(chat: chat.ref, path: path, byline: chat.ref.kind == .mono ? "Made by \(chat.ref.title)" : nil)
            let kind = path.lowercased()
            if kind.hasSuffix(".html") || kind.hasSuffix(".htm") {
                store.path.append(.transcript(.html(ref)))
            } else if [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"].contains(where: kind.hasSuffix) {
                store.path.append(.transcript(.image(ref)))
            } else {
                store.toast = "Open this file on the computer"
            }
        }
    }

    private func loadOlder(_ proxy: ScrollViewProxy) {
        guard !chat.loadingOlder, !chat.items.isEmpty, let backend = store.transcript else { return }
        chat.loadingOlder = true
        let first = chat.items.first?.id
        Task {
            await backend.loadOlder(chat)
            chat.loadingOlder = false
            if let first, chat.items.first?.id != first { proxy.scrollTo(first, anchor: .top) }
        }
    }

    private var headerSubtitle: String? {
        guard chat.ref.isChief, store.computer.status == .online else { return chat.subtitle }
        let waiting = store.chiefCommands?.openCount ?? 0
        if waiting > 0 { return "Beta · \(waiting) \(waiting == 1 ? "command waits" : "commands wait") for you" }
        return chat.isWorking ? "Beta · Working" : "Beta"
    }

    /// A session's menu (S63), or a Mono's details (S42).
    private var detailsAction: (icon: IconName, label: String, run: () -> Void)? {
        guard chat.unavailable == nil else { return nil }
        if chat.ref.isChief { return store.chiefBackend == nil ? nil : (.info, "Details", { store.path.append(.chief(.details)) }) }
        if chat.ref.kind == .mono { return store.monosBackend == nil ? nil : (.info, "Details", { store.path.append(.monos(.details(mono: chat.ref.id))) }) }
        guard let session = store.sessions.first(where: { $0.id == chat.ref.id }), store.sessionsBackend != nil else { return nil }
        return (.more, "Session actions", { typing = false; store.sessionSheet = .actions(session) })
    }

    @ViewBuilder private func footer(_ proxy: ScrollViewProxy) -> some View {
        if chat.unavailable != nil { BackToSessions(store: store) } else { bar(proxy) }
    }

    private func bar(_ proxy: ScrollViewProxy) -> some View {
        VStack(alignment: .trailing, spacing: 16) {
            if !atBottom || chat.jumpVisible {
                GlassIconButton(icon: .arrowDown, label: "Go to the latest message") { scrollToEnd(proxy) }
                    .padding(.trailing, Metric.margin)
                    .transition(.opacity)
            }
            VStack(spacing: 8) {
                if let error = chat.error {
                    Text(error).type(.meta, Tone.danger).padding(.horizontal, 24).frame(maxWidth: .infinity, alignment: .leading)
                }
                if !chat.queued.isEmpty { queue }
                if let heard = chat.dictation {
                    DictationCard(text: heard.text).padding(.bottom, 16)
                    DictationBar(state: heard) { dictation.stop(chat) }
                } else if readOnly {
                    ReadOnlyBar(request: store.composer?.canRequestControl == true ? { requestControl() } : nil)
                } else {
                    composerBox
                }
            }
        }
        .padding(.bottom, typing ? 8 : 2)
        .background(alignment: .bottom) { BottomFade(height: 88).ignoresSafeArea(edges: .bottom) }
        .animation(.easeOut(duration: 0.15), value: atBottom)
    }

    private var composerBox: some View {
        // Attachments and dictation need a backend that can send them.
        let composer = store.composer != nil
        return Composer(
            text: $chat.draft,
            placeholder: placeholder,
            isWorking: chat.isWorking,
            canSend: chat.canSend,
            blocked: blocked ?? cloudWait,
            blockedByCloud: blocked == nil && cloudWait != nil,
            attachments: chat.attachments,
            model: chat.catalog?.modelLabel,
            access: chat.catalog?.accessLabel,
            onSend: { send() },
            onStop: { if let backend = store.backend { Task { await chat.run { try await backend.stop(chat) } } } },
            onAttach: { if composer { adding = true } },
            onDictate: composer ? { Task { typing = false; await dictation.start(chat) } } : nil,
            onModel: { chat.sheet = .model },
            onRemove: { file in chat.attachments.removeAll { $0.id == file.id } },
            focus: $typing
        )
    }

    private var queue: some View {
        QueueList(chat: chat) {
            guard let first = chat.queued.first, let backend = store.backend else { return }
            chat.queued.removeFirst()
            Task { await chat.run { try await backend.send(first.text, to: chat) } }
        } edit: { message in
            chat.draft = message.text
            chat.queued.removeAll { $0.id == message.id }
            typing = true
        }
        .padding(.top, 4)
        // The design leaves this much between the queue and the box.
        .padding(.bottom, 56)
    }

    private func send() {
        guard let backend = store.backend else { return }
        Task { await chat.send(with: backend, computer: store.computer.name) }
    }

    private func retry(_ message: UnsentMessage) {
        guard let backend = store.backend, store.computer.status == .online, store.computer.canControl else { return }
        Task {
            let sent = await chat.retry(with: backend, computer: store.computer.name)
            if message.lost, message.wake, sent != false { store.cloudRequested(.resume, in: chat) }
        }
    }

    private func takePhoto() {
        Task {
            if await CameraAccess.allowed() { source = .camera } else { chat.note(.camera) }
        }
    }

    private func requestControl() {
        Task {
            do {
                try await store.composer?.requestControl()
                store.toast = "Confirm it on \(store.computer.name)"
            } catch {
                store.toast = error.localizedDescription
            }
        }
    }

    private func usageLimit(_ limit: UsageLimit) -> some View {
        let others = chat.catalog.map { catalog in catalog.usableAccounts.filter { $0.id != catalog.account } } ?? []
        return VStack(alignment: .leading, spacing: 18) {
            UsageLimitCard(
                limit: limit, now: store.clock(), canSend: canSend,
                switchAccount: others.isEmpty || !canSend ? nil : { chat.sheet = .model }
            ) { atReset, enabled in
                guard let composer = store.composer else { return }
                Task {
                    do {
                        try await composer.resumeUsage(chat, atReset: atReset, enabled: enabled, wake: false)
                    } catch let refused as SendRefused where refused.code == "wake_required" {
                        chat.sheet = .wake(WakeRequest(action: .resume(atReset: atReset), instance: chat.cloudInstance ?? "Cloud instance", price: chat.cloudPrice))
                    } catch {
                        store.toast = error.localizedDescription
                    }
                }
            }
            if !others.isEmpty, canSend {
                OtherAccounts(accounts: others, usage: chat.usage) { account in
                    guard let composer = store.composer else { return }
                    Task { await chat.run { try await composer.configure(.account(account.id), in: chat) } }
                }
            }
        }
        .task {
            if chat.catalog == nil { try? await store.composer?.loadCatalog(chat) }
            try? await store.composer?.loadUsage(chat)
        }
    }

    private var canSend: Bool { store.computer.status == .online && store.computer.canControl }
    /// Known to be read only, not merely out of reach.
    private var readOnly: Bool { store.computer.status == .online && !store.computer.canControl }

    /// Nothing can be sent while the instance starts or the session moves.
    private var cloudWait: String? {
        if chat.moveBack?.phase == .moving { return "Moving back to \(store.computer.name)…" }
        guard let cloud = chat.cloud, chat.moveBack == nil else { return nil }
        if cloud.moving { return cloud.moveFailed ? nil : "Moving to the cloud…" }
        // Also a start without its steps (a plain resume): the computer refuses a message until it is done.
        return cloud.starting || cloud.state == .starting ? "Starting the instance…" : nil
    }

    private var placeholder: String {
        if chat.armed == "btw" { return "Ask a side question" }
        if chat.armed == "draft" { return "Write a draft" }
        if chat.isWorking { return "Send a follow-up…" }
        if chat.ref.kind == .session { return "Send a follow-up" }
        return "Message \(chat.ref.title.count > 18 ? "this Mono" : chat.ref.title)"
    }

    private var blocked: String? {
        if store.computer.status != .online {
            return switch store.computer.status {
            case .offline: "\(store.computer.name) is offline"
            case .noRelay: "Can't reach the relay"
            default: "Reconnecting to \(store.computer.name)…"
            }
        }
        return store.computer.canControl ? nil : "Read only. You can read, not send."
    }

    private func scrollToEnd(_ proxy: ScrollViewProxy) {
        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.25)) { proxy.scrollTo(Self.bottom, anchor: .bottom) }
    }

    /// The design's gap between two entries.
    static func space(before item: ChatItem.Content, after previous: ChatItem.Content?) -> CGFloat {
        guard let previous else { return 0 }
        switch (previous, item) {
        case (.day, .fromMono): return 4
        case (.day, _): return 6
        case (.user(let text), .speaker): return UserBubble.isLong(text) ? 10 : 14
        case (.fromMono, .speaker): return 12
        case (_, .user), (_, .speaker), (.user, _), (_, .fromMono): return 14
        case (.fromMono, .monoMessages): return 16
        case (.failure, .caption): return 16
        case (.caption, .failure): return 8
        case (_, .day), (.approval, _), (.question, _), (.browser, _): return 14
        case (.editsAllowed, _): return 14
        case (_, .editsAllowed): return 8
        case (.speaker, _): return 8
        case (.text, .work(_, let running, _)): return running ? 6 : 8
        case (.text, .live(let work)): return work.finished ? 10 : 6
        case (.work, _): return 8
        case (.stopped, _), (_, .visual), (.text, .document): return 10
        case (.document, _), (.sessions, .choices): return previous.isDocument && item.isSessions ? 10 : 14
        case (_, .changes), (.visual, _): return 12
        case (.live, _), (_, .live), (_, .stopped), (_, .choices): return 10
        default: return 12
        }
    }
}

private extension ChatItem.Content {
    var isDocument: Bool { if case .document = self { true } else { false } }
    var isSessions: Bool { if case .sessions = self { true } else { false } }
}

private struct ChatItemView: View {
    let item: ChatItem
    let store: AppStore
    let chat: ChatStore

    var body: some View {
        switch item.content {
        case .day(let label):
            Text(label).type(.caption, Tone.muted).frame(maxWidth: .infinity, minHeight: 28).accessibilityAddTraits(.isHeader)
        case .user(let text):
            UserBubble(text: text)
        case .speaker(let name, let look, let time):
            HStack(spacing: 8) {
                PixelMono(look, size: 22)
                Text(name).type(.metaMedium).lineLimit(1).frame(maxWidth: 210, alignment: .leading).fixedSize()
                Text(time).type(.caption, Tone.muted)
            }
            .frame(minHeight: 24)
            .accessibilityElement(children: .combine)
        case .text(let text):
            message(text)
        case .work(let label, let running, let detail):
            Button { if let detail { store.path.append(.transcript(.activity(detail))) } } label: {
                HStack(spacing: 8) {
                    if running { Spinner() } else { Icon(.chevronRight, size: 18) }
                    Text(label).type(.label, running ? Tone.accent : Tone.soft)
                }
                .foregroundStyle(running ? Tone.accent : Tone.muted)
                .frame(minHeight: 36)
                .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .disabled(detail == nil)
            .accessibilityElement(children: .combine)
            .accessibilityHint(detail == nil ? "" : "Shows what the turn did")
        case .live(let work):
            VStack(alignment: .leading, spacing: 0) {
                if work.titleBelow { StepList(steps: work.steps) }
                HStack(spacing: 8) {
                    if work.finished {
                        Icon(.chevronRight, size: 18).foregroundStyle(Tone.muted)
                    } else {
                        Spinner().foregroundStyle(Tone.accent)
                    }
                    Text(work.title).type(.label, Tone.soft)
                }
                .frame(minHeight: 36)
                if !work.titleBelow { StepList(steps: work.steps) }
            }
        case .files(let files):
            RowGroup(files, id: \.self) { file in ListRow(icon: .code, title: file.name, subtitle: file.note, trailing: .none) }
        case .notice(let text, let isError):
            Text(text).type(.meta, isError ? Tone.danger : Tone.muted).frame(maxWidth: .infinity, alignment: .leading)
        case .approval(let request):
            let request = store.resolved(request)
            // With approvals off the computer takes no answer: the card under the chat says so (S226).
            if store.remoteApprovals { ApprovalCard(
                request: request, now: store.clock(), answers: store.answers(for: request), canControl: store.computer.canControl,
                state: store.state(request), computer: store.computer.name,
                onDetails: { store.path.append(.approvals(.request(chat.ref, id: request.id))) },
                onAlways: { chat.sheet = .alwaysAllow(request) }
            ) { answer in
                Task { await store.answer(request, with: answer) }
            } }
        case .browser(let card):
            BrowserCardView(store: store, card: card)
        case .editsAllowed(let time):
            Button {
                store.path.append(.approvals(.allowed(.session(chat.ref))))
            } label: {
                Banner(icon: .shieldCheck, title: "File edits allowed in this session", subtitle: "From this phone · \(time)", style: .success, action: store.backend is any AllowListBackend ? "Undo" : nil)
            }
            .buttonStyle(PressableStyle())
            .disabled(!(store.backend is any AllowListBackend))
        case .question(let request):
            QuestionCard(
                request: request, canAnswer: store.computer.canControl && store.computer.status == .online,
                draft: Binding(get: { chat.questionDraft.flatMap { $0.requestId == request.id ? $0 : nil } ?? QuestionDraft(requestId: request.id) }, set: { chat.questionDraft = $0 })
            ) { answer in
                if let backend = store.backend { Task { await chat.run { try await backend.answer(request, in: chat, with: answer) } } }
            }
            .simultaneousGesture(TapGesture().onEnded {
                if store.canAnswerNow, request.deadline != nil, let backend = store.backend as? any ApprovalsBackend { Task { try? await backend.keepOpen(request, in: chat) } }
            })
            .id(request.id)
        case .document(let card):
            OpenCard(icon: .note, title: card.ref.title, note: card.note) { store.path.append(.transcript(.document(card.ref))) }
        case .sessions(let sessions):
            VStack(spacing: 8) {
                ForEach(sessions) { session in
                    OpenCard(icon: .terminal, title: session.chat.title, note: session.note) { store.open(session.chat) }
                }
            }
        case .choices(let options, let chosen):
            FlowRow {
                ForEach(options, id: \.self) { option in
                    Chip(label: option, chosen: option == chosen) { send(option) }
                        .disabled(chosen != nil || !canSend || replied)
                        .opacity(chosen != nil && option != chosen ? 0.45 : 1)
                }
            }
        case .visual(let card):
            VisualView(node: card.tree, onEvent: canSend ? { handler, value in
                guard let backend = store.transcript else { return }
                Task { await chat.run { try await backend.dispatch(handler, value, on: card, in: chat) } }
            } : nil)
        case .fromMono(let note):
            MonoNoteCard(note: note)
        case .monoMessages(let on):
            Toggle(isOn: .constant(on)) {
                HStack(spacing: 14) {
                    Icon(.people)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Messages from other Monos").type(.row)
                        Text("Your instructions always come first").type(.meta, Tone.muted)
                    }
                }
            }
            .toggleStyle(PillToggleStyle())
            .padding(.horizontal, 16)
            .frame(minHeight: 66)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
        case .stopped(let text):
            HStack(spacing: 8) {
                Icon(.cancelCircle, size: 18)
                Text(text).type(.label, Tone.danger)
            }
            .foregroundStyle(Tone.danger)
            .frame(minHeight: 36)
            .accessibilityElement(children: .combine)
        case .failure(let failure):
            FailureCard(
                failure: failure,
                onDetails: { chat.sheet = .failure(failure) },
                onSwitchAccount: canSend && store.composer != nil ? { chat.sheet = .model } : nil,
                onRetry: failure.canRetry && canSend && !replied ? { send("Try again") } : nil
            )
        case .changes(let rows):
            if rows.count == 1, let row = rows.first, let title = row.title {
                OpenCard(icon: row.kind == .changes ? .code : .pr, title: title, note: row.note) { openProjectPage(row.kind == .changes ? .changes : .git, fallback: "Pull request") }
            } else {
                RowGroup(rows) { row in
                    Button { openProjectPage(row.kind == .changes ? .changes : .git, fallback: row.kind == .changes ? "Changes" : "Pull request") } label: {
                        ListRow(icon: row.kind == .changes ? .code : .pr, title: row.kind == .changes ? "Changes" : "Pull request", subtitle: row.note, value: row.stat)
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
        case .caption(let text):
            Text(text).type(.meta, Tone.muted).padding(.horizontal, 4)
        }
    }

    private var canSend: Bool { store.computer.status == .online && store.computer.canControl }

    /// The changes or the branch of this session's working copy.
    private func openProjectPage(_ tab: ProjectTab, fallback: String) {
        if let session = store.sessions.first(where: { $0.id == chat.ref.id }), store.sessionsBackend?.offersProjectPages == true {
            store.path.append(.files(.project(session.projectRef, tab: tab)))
        } else {
            store.path.append(.upcoming(fallback))
        }
    }

    private func send(_ text: String) {
        guard canSend, let backend = store.backend else { return }
        Task { await chat.reply(text, to: item.id, with: backend) }
    }

    /// Its button was used, or a message is on its way.
    private var replied: Bool { chat.sending || chat.repliedTo.contains(item.id) }

    private var isActed: Bool { chat.sheet == .actions(item: item.id) }

    private func message(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            MarkdownView(text: text) { source in
                store.path.append(.transcript(.diagram(DiagramRef(chat: chat.ref, title: "Diagram", byline: "Diagram by \(chat.ref.title)", source: source))))
            }
            .padding(.horizontal, isActed ? 12 : 0)
            .padding(.vertical, isActed ? 12 : 0)
            .background(isActed ? Tone.bubble : .clear, in: RoundedRectangle(cornerRadius: 21, style: .continuous))
            .padding(.horizontal, isActed ? -4 : 0)
            if let reaction = chat.reactions[item.id] {
                Text(MessageActions.glyph(reaction)).font(.system(size: 14))
                    .padding(.horizontal, 8).padding(.vertical, 3)
                    .background(Tone.raised, in: Capsule())
                    .accessibilityLabel("Your reaction \(reaction)")
            }
        }
        .contentShape(Rectangle())
        .onLongPressGesture { chat.sheet = .actions(item: item.id) }
        .accessibilityAction(named: "Message actions") { chat.sheet = .actions(item: item.id) }
    }
}

/// S226.
struct RemoteOffCard: View {
    let computer: String
    let stop: () -> Void

    var body: some View {
        VStack(spacing: 14) {
            Banner(icon: .shield, title: "Answer this on \(computer)", subtitle: "Remote approvals are off there.", style: .warning)
            RowGroup([0, 1], id: \.self) { index in
                if index == 0 {
                    ListRow(icon: .computer, title: "How to turn them on", subtitle: "Settings, Web app, Remote approvals", trailing: .none)
                } else {
                    Button(action: stop) { ListRow(icon: .stop, title: "Stop the turn", subtitle: "The session stays", trailing: .none) }
                        .buttonStyle(RowButtonStyle())
                }
            }
        }
    }
}
