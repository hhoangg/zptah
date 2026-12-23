import SwiftUI

/// S53 one request in full; S59 when answering from a phone is off; S174 when the computer cut the text; S175 after
/// the answer. The request is the first one pending in the chat.
struct ApprovalScreen: View {
    let store: AppStore
    let chatRef: ChatRef
    let requestId: String?
    @State private var chat: ChatStore
    @State private var shown: ApprovalRequest?
    @Environment(\.dismiss) private var dismiss

    init(store: AppStore, chat: ChatRef, requestId: String?) {
        self.store = store
        chatRef = chat
        self.requestId = requestId
        _chat = State(initialValue: ChatStore(chat))
    }

    private var pending: [ApprovalRequest] {
        let inChat = chat.items.compactMap { item in if case .approval(let request) = item.content { request } else { nil } }
        if !inChat.isEmpty { return inChat }
        return store.inbox.compactMap { item in if case .approval(let request) = item, request.chat.id == chatRef.id { request } else { nil } }
    }

    private var current: ApprovalRequest? {
        if let requestId { return pending.first { $0.id == requestId } ?? shown }
        return pending.first ?? shown
    }

    /// A Mono may wait because of its browser instead.
    private var card: BrowserApproval? {
        chat.items.lazy.compactMap { item in if case .browser(let card) = item.content { card } else { nil } }.first
    }

    var body: some View {
        Group {
            if current == nil, let card {
                BrowserApprovalScreen(store: store, chat: chatRef, cardId: card.id, opened: chat)
            } else {
                page
            }
        }
        .onAppear { store.backend?.open(chat) }
        .onDisappear { if !store.path.contains(.chat(chatRef)) { store.backend?.close(chat) } }
        // Kept after it left the list, so the page can say what happened to it.
        .onChange(of: pending.first { requestId == nil || $0.id == requestId }, initial: true) { _, now in if let now { shown = now } }
    }

    private var page: some View {
        let request = current.map(store.resolved)
        return Page(title: "Needs your approval", subtitle: subtitle(request), content: {
            if !store.remoteApprovals {
                off(request)
            } else if let request {
                if request.truncated { cut(request) } else { detail(request) }
                if let state = state(request) { AnswerStatusBanner(state: state, computer: store.computer.name).padding(.top, 14) }
            } else {
                NothingWaits(chat: chat, message: "This request was answered.")
            }
        }, footer: {
            footer(request)
        })
    }

    private func subtitle(_ request: ApprovalRequest?) -> String {
        guard let request, let at = pending.firstIndex(where: { $0.id == request.id }), pending.count > 1 else { return chatRef.title }
        return "\(at + 1) of \(pending.count) · \(chatRef.title)"
    }

    private func state(_ request: ApprovalRequest) -> AnswerState? {
        if let state = store.state(request) { return state }
        if request.needsDesktop { return .needsDesktop }
        if store.computer.status != .online { return .linkLost }
        if !store.computer.canControl { return .readOnly }
        if shown != nil, !pending.contains(where: { $0.id == request.id }) { return .gone }
        return nil
    }

    @ViewBuilder private func detail(_ request: ApprovalRequest) -> some View {
        let color = request.risk.map { $0.pill == .success ? Tone.success : $0.pill == .warning ? Tone.warning : Tone.danger } ?? Tone.text
        let fill = request.risk.map { $0.pill == .success ? Tone.successFill : $0.pill == .warning ? Tone.warningFill : Tone.dangerFill } ?? Tone.raised
        RequestTitle(
            icon: request.risk == .high ? .shieldAlert : .shield, color: color, fill: fill, title: HiddenText.label(request.title),
            subtitle: [request.asker == chatRef.title && request.project == nil ? nil : request.asker, request.at.map { Format.ago($0, now: store.clock()) }, request.project].compactMap { $0 }.joined(separator: " · ")
        )
        if request.risk != nil || request.irreversible {
            HStack(spacing: 15) {
                if let risk = request.risk {
                    Button { store.path.append(.approvals(.risk)) } label: { StatusPill(text: risk.label, style: risk.pill).touchTarget(height: 24) }
                        .buttonStyle(PressableStyle())
                        .accessibilityHint("Explains the levels")
                }
                if request.irreversible { StatusPill(text: "Cannot be undone", style: .neutral) }
            }
            .padding(.top, 16)
        }
        if !request.summary.isEmpty { Text(request.summary).type(.labelRegular, Tone.soft).padding(.top, 14) }
        if !request.detail.isEmpty {
            PartLabel(text: request.kind == .command ? "Full command" : "Full request").padding(.top, 16)
            RequestWell(text: request.detail).padding(.top, 8)
        }
        if let why = request.why {
            PartLabel(text: "Why \(request.asker) asks").padding(.top, 16)
            Text(why).type(.labelRegular, Tone.soft).fixedSize(horizontal: false, vertical: true).padding(.top, 8)
        }
        let facts = request.facts + [ApprovalRequest.Fact(icon: IconName.terminal.rawValue, title: chatRef.kind == .mono ? "Open the chat" : "Open the session", value: "", opens: true)]
        FactGroup(facts: facts) { fact in
            if fact.title.hasPrefix("Open the") { store.open(chatRef) } else { store.path.append(.upcoming(fact.title)) }
        }
        .padding(.top, 14)
        Text(footnote(request)).type(.meta, Tone.muted).padding(.top, 18)
    }

    private func footnote(_ request: ApprovalRequest) -> String {
        if let note = ApprovalPolicy.note(for: request, canControl: store.computer.canControl) { return note }
        if request.risk == .high { return "Allow once covers this request only. A phone cannot always allow high-risk steps." }
        return "Allow once covers this request only."
    }

    /// S174.
    @ViewBuilder private func cut(_ request: ApprovalRequest) -> some View {
        MarkedText(segments: HiddenText.label(request.title)).type(.title).padding(.top, 2).accessibilityAddTraits(.isHeader)
        RequestWell(text: request.detail).padding(.top, 10)
        Text(request.totalCharacters.map { "Showing the first \(Format.grouped(HiddenText.maxDetail)) of \(Format.grouped($0)) characters." } ?? "Only the start of this request was sent.")
            .type(.meta, Tone.muted).padding(.top, 12)
        Banner(icon: .keyhole, title: "Allow once is off", subtitle: "Read it all on the computer.", style: .warning).padding(.top, 12)
        PartLabel(text: "Also answered on the computer").padding(.top, 18)
        RowGroup([0, 1], id: \.self) { index in
            if index == 0 {
                ListRow(icon: .computer, title: "Requests it does not send", subtitle: "You can still deny them here", trailing: .none)
            } else {
                ListRow(icon: .eye, title: "Hidden characters in the text", subtitle: "Shown as marks so you can see them", trailing: .none)
            }
        }
        .padding(.top, 8)
    }

    /// S59.
    @ViewBuilder private func off(_ request: ApprovalRequest?) -> some View {
        Banner(icon: .keyhole, title: "Answering from here is off", subtitle: "Turn on Remote approvals in zptah.", style: .warning)
        if let request {
            VStack(alignment: .leading, spacing: 12) {
                MarkedText(segments: HiddenText.label(request.title)).type(.headline)
                if !request.summary.isEmpty { Text(request.summary).type(.labelRegular, Tone.soft) }
                RequestWell(text: request.detail, color: Tone.text, fill: Tone.background, padding: 12)
                HStack(spacing: 9) {
                    Button("Deny") {}.buttonStyle(PillButtonStyle(variant: .secondary))
                    Button("Allow once") {}.buttonStyle(PillButtonStyle(variant: .primary))
                }
                .disabled(true)
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
            .padding(.top, 14)
        }
        PartLabel(text: "How to turn it on").padding(.top, 18)
        RowGroup([0, 1, 2], id: \.self) { index in
            switch index {
            case 0: ListRow(icon: .computer, title: "Open zptah on \(store.computer.name)", subtitle: "Settings, then Web app", trailing: .none)
            case 1: ListRow(icon: .shield, title: "Turn on Remote approvals", subtitle: "Allow once and Deny only", trailing: .none)
            default: ListRow(icon: .phone, title: "Give this phone Control", subtitle: "Read-only devices cannot answer", trailing: .none)
            }
        }
        .padding(.top, 8)
    }

    @ViewBuilder private func footer(_ request: ApprovalRequest?) -> some View {
        if !store.remoteApprovals {
            if store.composer?.canRequestControl == true, !store.computer.canControl {
                ActionFooter {
                    Button("Request control") { requestControl() }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                }
            }
        } else if let request {
            let answers = store.answers(for: request)
            let done = store.state(request).map { $0 == .sent || $0 == .gone || $0 == .unconfirmed } ?? false
            if !answers.isEmpty, !done {
                ActionFooter {
                    if answers == [.deny] {
                        Button("Deny") { answer(request, .deny) }.buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
                        Button("Leave it for the computer") { dismiss() }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                    } else {
                        Button("Allow once") { answer(request, .allowOnce) }.buttonStyle(PillButtonStyle(height: 50))
                        Button("Deny") { answer(request, .deny) }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                        if answers.contains(.allowForSession) {
                            Button("Always allow in this session") { chat.sheet = .alwaysAllow(request) }.buttonStyle(PillButtonStyle(variant: .ghost, height: 36))
                        }
                    }
                }
                .armed(for: AppStore.key(request))
                .bottomSheet(item: $chat.sheet, height: ChatSheetView.height) { sheet in
                    ChatSheetView(store: store, chat: chat, sheet: sheet) { chat.sheet = nil }
                }
            }
        }
    }

    /// Leaves the page once the computer has the answer.
    private func answer(_ request: ApprovalRequest, _ answer: ApprovalPolicy.Answer) {
        Task {
            await store.answer(request, with: answer)
            if store.state(request) == nil { dismiss() }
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
}

/// S175: every state the page can be in after a tap, one under the other. The sample app only; each banner is the one
/// the real page shows.
struct AnswerStatesScreen: View {
    let store: AppStore

    var body: some View {
        Page(title: "Needs your approval", subtitle: "After you answer", content: {
            PartLabel(text: "Right after a tap")
            VStack(spacing: 12) {
                AnswerStatusBanner(state: .new, computer: store.computer.name)
                AnswerStatusBanner(state: .sent, computer: store.computer.name)
            }
            .padding(.top, 8)
            PartLabel(text: "When it did not work").padding(.top, 20)
            VStack(spacing: 12) {
                ForEach([AnswerState.unconfirmed, .gone, .linkLost, .readOnly], id: \.self) { AnswerStatusBanner(state: $0, computer: store.computer.name) }
            }
            .padding(.top, 8)
        }, footer: {
            ActionFooter {
                Button("Back to the Inbox") {
                    store.path = []
                    store.tab = .inbox
                }
                .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            }
        })
    }
}
