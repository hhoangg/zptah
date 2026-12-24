import SwiftUI

/// S56, S57 and S176: the pending question of a chat on its own page. Typing your own answer takes the whole page.
struct QuestionScreen: View {
    let store: AppStore
    let chatRef: ChatRef
    @State private var chat: ChatStore
    @State private var seen = false
    @FocusState private var typing: Bool
    /// The question whose own answer is being written. Not the focus itself: the field that took it goes away with
    /// the card, and the focus with it.
    @State private var writing: String?
    @Environment(\.dynamicTypeSize) private var typeSize

    init(store: AppStore, chat: ChatRef) {
        self.store = store
        chatRef = chat
        _chat = State(initialValue: store.page(of: chat))
    }

    private var request: QuestionRequest? {
        chat.items.lazy.compactMap { item in if case .question(let request) = item.content, !request.questions.isEmpty { request } else { nil } }.first
    }

    private var canAnswer: Bool { store.canAnswerNow }

    /// The pending question takes an answer of your own, and you are writing one.
    private var ownShown: Bool {
        guard let request else { return false }
        let draft = draft(request)
        let question = request.questions[min(draft.page, request.questions.count - 1)]
        return question.allowsOwnAnswer && (writing == question.id || typing || !(draft.answer.own[question.id] ?? "").isEmpty)
    }

    var body: some View {
        // Your own answer keeps the page still: the field and its buttons fit above the keyboard. Not on a short
        // screen, where a page that cannot scroll is pushed up and its header ends up under the status bar.
        Page(title: "Question", subtitle: chat.subtitle ?? chatRef.title, scrolls: !(ownShown && typeSize <= .xLarge && UIScreen.main.bounds.height >= 750)) {
            // Once a second, for the countdown only.
            TimelineView(.periodic(from: .now, by: 1)) { _ in
                VStack(alignment: .leading, spacing: 0) {
                    if let request { content(request) } else { NothingWaits(chat: chat, message: seen ? "The question is answered." : "Nothing here waits for an answer.") }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .onAppear { store.connect(chat, on: .approvals(.question(chatRef))) }
        .onChange(of: typing) { _, focused in
            guard focused, let request else { return }
            let page = min(draft(request).page, request.questions.count - 1)
            writing = request.questions[page].id
        }
        .onChange(of: request != nil, initial: true) { if request != nil { seen = true } }
        .task(id: chat.wantsKeyboard) {
            guard chat.wantsKeyboard else { return }
            try? await Task.sleep(for: .milliseconds(450))
            if !Task.isCancelled { typing = true; chat.wantsKeyboard = false }
        }
    }

    @ViewBuilder private func content(_ request: QuestionRequest) -> some View {
        let draft = draft(request)
        let index = min(draft.page, request.questions.count - 1)
        let question = request.questions[index]
        let own = draft.answer.own[question.id] ?? ""
        let left = request.deadline.map { max(0, Int($0.timeIntervalSince(store.clock()))) }
        if let left, left < 60 {
            RowGroup([0], id: \.self) { _ in
                ListRow(icon: .timer, title: "Continues without you in \(left) s", subtitle: "Touch the question to keep it open", iconColor: Tone.warning, trailing: .none)
            }
            .padding(.bottom, 14)
        }
        if question.allowsOwnAnswer, writing == question.id || typing || !own.isEmpty {
            ownAnswer(request, question, index)
        } else {
            QuestionCard(request: request, canAnswer: canAnswer, draft: binding(request), ownFocus: $typing) { answer in send(request, answer) }
                .simultaneousGesture(TapGesture().onEnded { keepOpen(request) })
        }
        if index > 0 {
            PartLabel(text: "Already answered").padding(.top, 16)
            RowGroup(Array(request.questions.prefix(index))) { question in
                Button { chat.questionDraft?.page = request.questions.firstIndex { $0.id == question.id } ?? 0 } label: {
                    ListRow(icon: .success, title: HiddenText.name(question.header ?? question.prompt), subtitle: Self.answered(question, draft.answer), iconColor: Tone.success)
                }
                .buttonStyle(RowButtonStyle())
            }
            .padding(.top, 8)
        }
        if let left, left >= 60 {
            Text("Continues without an answer in \(left / 60) min \(left % 60) s.").type(.meta, Tone.muted).padding(.top, 16)
        }
        if chat.answerFailed {
            if store.showsStateGallery { PartLabel(text: "When it cannot be sent").padding(.top, 16) }
            Banner(icon: .warning, title: chat.answerUnconfirmed ? "No reply from the computer" : "Answer not sent", subtitle: chat.answerUnconfirmed ? "It may have your answer. Check the chat before you send it again." : "Try again.", style: .danger).padding(.top, 8)
        }
    }

    /// S56.
    private func ownAnswer(_ request: QuestionRequest, _ question: QuestionRequest.Question, _ index: Int) -> some View {
        let draft = binding(request)
        let last = index == request.questions.count - 1
        return VStack(alignment: .leading, spacing: 0) {
            Text(request.questions.count > 1 ? "Question \(index + 1) of \(request.questions.count)" : "Question").type(.metaMedium, Tone.accent)
            QuestionHeader(question: question).padding(.top, 6)
            Text(question.prompt).type(.headline).fixedSize(horizontal: false, vertical: true).padding(.top, 6)
            VStack(spacing: 8) {
                ForEach(question.options) { option in
                    let selected = draft.wrappedValue.answer.choices[question.id, default: []].contains(option.id)
                    Button { draft.wrappedValue.answer = QuestionCard.toggling(option.id, in: question, draft.wrappedValue.answer) } label: {
                        QuestionCard.OptionLabel(option: option, isSelected: selected, isMulti: question.allowsSeveral)
                    }
                    .buttonStyle(PressableStyle())
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
            }
            .padding(.top, 12)
            Text("Your own answer").type(.metaMedium, Tone.soft).padding(.top, 8)
            TextField("", text: Binding(get: { draft.wrappedValue.answer.own[question.id] ?? "" }, set: { draft.wrappedValue.answer.own[question.id] = $0 }), axis: .vertical)
                .focused($typing)
                .lineLimit(1...5)
                .type(.body)
                .accessibilityLabel("Your own answer")
                .padding(.horizontal, 16)
                .frame(minHeight: 50)
                .background(Tone.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(typing ? Tone.accent : Tone.border, lineWidth: 1))
                .padding(.top, 7)
            HStack(spacing: 41) {
                Button("Skip") { send(request, nil) }.buttonStyle(PillButtonStyle(variant: .secondary))
                Button(last ? "Send" : "Continue") {
                    if last { send(request, QuestionCard.trimmed(draft.wrappedValue.answer)) } else { typing = false; draft.wrappedValue.page = index + 1 }
                }
                .buttonStyle(PillButtonStyle())
                .disabled(!QuestionCard.isAnswered(question, draft.wrappedValue.answer))
            }
            .padding(.top, 12)
        }
        .disabled(!canAnswer)
        .onAppear { keepOpen(request) }
        .task {
            // The card's field is gone by now; this one takes the focus over.
            try? await Task.sleep(for: .milliseconds(100))
            if !Task.isCancelled, canAnswer { typing = true }
        }
    }

    private func draft(_ request: QuestionRequest) -> QuestionDraft {
        if let draft = chat.questionDraft, draft.requestId == request.id { return draft }
        return QuestionDraft(requestId: request.id)
    }

    private func binding(_ request: QuestionRequest) -> Binding<QuestionDraft> {
        Binding(get: { draft(request) }, set: { chat.questionDraft = $0 })
    }

    static func answered(_ question: QuestionRequest.Question, _ answer: QuestionAnswer) -> String {
        let chosen = question.options.filter { answer.choices[question.id, default: []].contains($0.id) }.map(\.label)
        let own = answer.own[question.id].map { [$0] } ?? []
        let all = chosen + own
        return all.isEmpty ? "Skipped" : all.joined(separator: ", ")
    }

    private func keepOpen(_ request: QuestionRequest) {
        guard canAnswer, request.deadline != nil, let backend = store.backend as? any ApprovalsBackend else { return }
        Task { try? await backend.keepOpen(request, in: chat) }
    }

    private func send(_ request: QuestionRequest, _ answer: QuestionAnswer?) {
        guard canAnswer, let backend = store.backend else { return }
        typing = false
        chat.answerFailed = false
        chat.answerUnconfirmed = false
        Task {
            do {
                try await backend.answer(request, in: chat, with: answer)
            } catch {
                chat.answerUnconfirmed = (error as? SendRefused)?.code == "timeout"
                chat.answerFailed = true
            }
        }
    }
}
