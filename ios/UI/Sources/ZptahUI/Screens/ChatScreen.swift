import SwiftUI

/// S04 Mono chat. A session opens in the same view (S62).
struct ChatScreen: View {
    let store: AppStore
    @State private var chat: ChatStore
    @State private var atBottom = true
    @FocusState private var typing: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private static let bottom = "bottom"

    init(store: AppStore, ref: ChatRef) {
        self.store = store
        _chat = State(initialValue: ChatStore(ref))
    }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(chat.items.enumerated()), id: \.element.id) { index, item in
                        ChatItemView(item: item, store: store, chat: chat)
                            .padding(.top, Self.space(before: item.content, after: index > 0 ? chat.items[index - 1].content : nil))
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
            }
            .defaultScrollAnchor(chat.opensAtTop ? .top : .bottom)
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .top, spacing: 0) {
                PageHeader(title: chat.ref.title, subtitle: chat.subtitle, action: (.info, "Details", { store.path.append(.upcoming("Details")) }))
                    .background { HeaderFade() }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) { footer(proxy) }
            .onChange(of: chat.items.count) { before, _ in
                if before == 0, chat.opensAtTop { atBottom = false } else if atBottom { scrollToEnd(proxy) }
            }
            .onChange(of: typing) { if typing, atBottom { scrollToEnd(proxy) } }
        }
        .background(Tone.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .swipeToGoBack()
        .onAppear { store.backend?.open(chat) }
        .onDisappear { store.backend?.close(chat) }
    }

    private func footer(_ proxy: ScrollViewProxy) -> some View {
        VStack(alignment: .trailing, spacing: 16) {
            if !atBottom {
                GlassIconButton(icon: .arrowDown, label: "Go to the latest message") { scrollToEnd(proxy) }
                    .padding(.trailing, Metric.margin)
                    .transition(.opacity)
            }
            VStack(spacing: 8) {
                if let error = chat.error {
                    Text(error).type(.meta, Tone.danger).padding(.horizontal, 24).frame(maxWidth: .infinity, alignment: .leading)
                }
                Composer(
                    text: $chat.draft,
                    placeholder: chat.isWorking ? "Send a follow-up…" : "Message \(chat.ref.kind == .mono ? chat.ref.title : "this session")",
                    isWorking: chat.isWorking,
                    canSend: chat.canSend,
                    blocked: blocked,
                    onSend: { if let backend = store.backend { Task { await chat.send(with: backend) } } },
                    onStop: { if let backend = store.backend { Task { await chat.run { try await backend.stop(chat) } } } },
                    onAttach: { store.path.append(.upcoming("Attachments")) },
                    onDictate: { store.path.append(.upcoming("Dictation")) },
                    focus: $typing
                )
            }
        }
        .padding(.bottom, typing ? 8 : 2)
        .background(alignment: .bottom) { BottomFade(height: 88).ignoresSafeArea(edges: .bottom) }
        .animation(.easeOut(duration: 0.15), value: atBottom)
    }

    private var blocked: String? {
        if store.computer.status != .online { return store.computer.status == .offline ? "\(store.computer.name) is offline" : "Reconnecting to \(store.computer.name)…" }
        return store.computer.canControl ? nil : "Read only. You can read, not send."
    }

    private func scrollToEnd(_ proxy: ScrollViewProxy) {
        withAnimation(reduceMotion ? nil : .easeOut(duration: 0.25)) { proxy.scrollTo(Self.bottom, anchor: .bottom) }
    }

    /// The design's gap between two entries.
    static func space(before item: ChatItem.Content, after previous: ChatItem.Content?) -> CGFloat {
        guard let previous else { return 0 }
        switch (previous, item) {
        case (.day, _): return 4
        case (_, .user), (_, .speaker): return 14
        case (_, .day), (.approval, _), (.question, _): return 14
        case (.speaker, _), (_, .work), (.work, _): return 8
        default: return 12
        }
    }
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
            Text(text)
                .type(.body)
                .textSelection(.enabled)
                .padding(.horizontal, 16)
                .padding(.vertical, 9.5)
                .background(Tone.bubble, in: RoundedRectangle(cornerRadius: 21, style: .continuous))
                .padding(.leading, 48)
                .frame(maxWidth: .infinity, alignment: .trailing)
                .accessibilityLabel("You: \(text)")
        case .speaker(let name, let look, let time):
            HStack(spacing: 8) {
                PixelMono(look, size: 22)
                Text(name).type(.metaMedium)
                Text(time).type(.caption, Tone.muted)
            }
            .frame(minHeight: 24)
            .accessibilityElement(children: .combine)
        case .text(let text):
            Text(Self.markdown(text)).type(.body).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
        case .work(let label, let running):
            HStack(spacing: 8) {
                if running { Spinner() } else { Icon(.chevronRight, size: 18) }
                Text(label).type(.label, running ? Tone.accent : Tone.soft)
            }
            .foregroundStyle(running ? Tone.accent : Tone.muted)
            .frame(minHeight: 36)
            .accessibilityElement(children: .combine)
        case .files(let files):
            RowGroup(files, id: \.self) { file in ListRow(icon: .code, title: file.name, subtitle: file.note, trailing: .none) }
        case .notice(let text, let isError):
            Text(text).type(.meta, isError ? Tone.danger : Tone.muted).frame(maxWidth: .infinity, alignment: .leading)
        case .approval(let request):
            ApprovalCard(request: request, now: store.clock(), answers: store.answers(for: request), canControl: store.computer.canControl) { answer in
                Task { await store.answer(request, with: answer) }
            }
        case .question(let request):
            QuestionCard(request: request, canAnswer: store.computer.canControl && store.computer.status == .online) { answer in
                if let backend = store.backend { Task { await chat.run { try await backend.answer(request, in: chat, with: answer) } } }
            }
            .id(request.id)
        }
    }

    /// Bold, italics, code and links. Blocks (lists, tables, code) come with the full transcript in phase 3.
    private static func markdown(_ text: String) -> AttributedString {
        (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(text)
    }
}
