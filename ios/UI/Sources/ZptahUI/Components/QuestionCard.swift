import SwiftUI

/// A question from an agent, one page per question: choices, an own answer, Skip.
struct QuestionCard: View {
    let request: QuestionRequest
    let canAnswer: Bool
    @Binding var draft: QuestionDraft
    var ownFocus: FocusState<Bool>.Binding?
    /// `nil` skips.
    let onAnswer: (QuestionAnswer?) -> Void

    private var page: Int { min(draft.page, max(0, request.questions.count - 1)) }
    private var answer: QuestionAnswer {
        get { draft.answer }
        nonmutating set { draft.answer = newValue }
    }

    var body: some View {
        if let question = request.questions.indices.contains(page) ? request.questions[page] : nil {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Text(request.questions.count > 1 ? "Question \(page + 1) of \(request.questions.count)" : "Question").type(.metaMedium, Tone.accent)
                    Spacer()
                    if canAnswer {
                        Button { onAnswer(nil) } label: { Text("Skip").type(.metaMedium, Tone.muted).touchTarget(height: 18) }.buttonStyle(PressableStyle())
                    }
                }
                QuestionHeader(question: question)
                Text(question.prompt).type(.headline).fixedSize(horizontal: false, vertical: true)
                if question.allowsSeveral { Text("Select all that apply").type(.meta, Tone.muted) }
                ForEach(question.options) { option in
                    let selected = answer.choices[question.id, default: []].contains(option.id)
                    Button { answer = Self.toggling(option.id, in: question, answer) } label: {
                        OptionLabel(option: option, isSelected: selected, isMulti: question.allowsSeveral)
                    }
                    .buttonStyle(PressableStyle())
                    .accessibilityAddTraits(selected ? .isSelected : [])
                }
                if question.allowsOwnAnswer {
                    HStack(spacing: 10) {
                        Icon(.edit, size: 18).foregroundStyle(Tone.muted)
                        ownField(question)
                            .lineLimit(1...5)
                            .type(.labelRegular)
                            .accessibilityLabel("Your own answer")
                    }
                    .padding(.horizontal, 14)
                    .frame(minHeight: 46)
                    .background(Tone.background, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                }
                Button(page == request.questions.count - 1 ? "Send answer" : "Continue") {
                    if page == request.questions.count - 1 { onAnswer(Self.trimmed(answer)) } else { draft.page = page + 1 }
                }
                .buttonStyle(PillButtonStyle(variant: .primary, height: 48))
                .disabled(!Self.isAnswered(question, answer))
            }
            .disabled(!canAnswer)
            .padding(17)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
        }
    }

    @ViewBuilder private func ownField(_ question: QuestionRequest.Question) -> some View {
        let field = TextField("", text: Binding(get: { draft.answer.own[question.id] ?? "" }, set: { draft.answer.own[question.id] = $0 }), prompt: Text("Type your own answer").foregroundStyle(Tone.muted), axis: .vertical)
        if let ownFocus { field.focused(ownFocus) } else { field }
    }

    /// A single choice replaces the one before; a second tap takes a choice back.
    static func toggling(_ option: String, in question: QuestionRequest.Question, _ answer: QuestionAnswer) -> QuestionAnswer {
        var next = answer
        var chosen = answer.choices[question.id, default: []]
        if let index = chosen.firstIndex(of: option) { chosen.remove(at: index) } else { chosen = question.allowsSeveral ? chosen + [option] : [option] }
        next.choices[question.id] = chosen
        return next
    }

    static func isAnswered(_ question: QuestionRequest.Question, _ answer: QuestionAnswer) -> Bool {
        !answer.choices[question.id, default: []].isEmpty || !(answer.own[question.id] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    static func trimmed(_ answer: QuestionAnswer) -> QuestionAnswer {
        QuestionAnswer(choices: answer.choices.filter { !$0.value.isEmpty }, own: answer.own.mapValues { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.value.isEmpty })
    }

    struct OptionLabel: View {
        let option: QuestionRequest.Option
        let isSelected: Bool
        let isMulti: Bool

        var body: some View {
            HStack(spacing: 13) {
                ZStack {
                    let shape = RoundedRectangle(cornerRadius: isMulti ? 6 : 10, style: .continuous)
                    if isSelected {
                        shape.fill(Tone.inverseSurface)
                        Icon(.check, size: 14).foregroundStyle(Tone.inverse)
                    } else {
                        shape.strokeBorder(Tone.muted, lineWidth: 1.5)
                    }
                }
                .frame(width: 20, height: 20)
                VStack(alignment: .leading, spacing: 0) {
                    Text(option.label).type(.label)
                    if let detail = option.detail { Text(detail).type(.meta, Tone.muted) }
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 15)
            .padding(.vertical, 6)
            .frame(minHeight: 50)
            .background(isSelected ? Tone.raised : .clear, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(isSelected ? Tone.muted : Tone.border, lineWidth: 1))
            .contentShape(Rectangle())
            .accessibilityElement(children: .combine)
        }
    }
}

/// The short name a question carries, above its text. An older computer sends none.
struct QuestionHeader: View {
    let question: QuestionRequest.Question

    var body: some View {
        if let header = question.header, !header.isEmpty {
            Text(HiddenText.name(header)).type(.meta, Tone.muted).fixedSize(horizontal: false, vertical: true)
        }
    }
}
