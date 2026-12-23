import SwiftUI

/// S54, S55 and S173: a Mono's browser card in full. The buttons come from `ApprovalPolicy`.
struct BrowserApprovalScreen: View {
    let store: AppStore
    let chatRef: ChatRef
    let cardId: String
    /// Set when the page around this one has already opened the chat.
    private let opens: Bool
    @State private var chat: ChatStore
    @State private var shown: BrowserApproval?
    @Environment(\.dismiss) private var dismiss

    init(store: AppStore, chat: ChatRef, cardId: String, opened: ChatStore? = nil) {
        self.store = store
        chatRef = chat
        self.cardId = cardId
        opens = opened == nil
        _chat = State(initialValue: opened ?? ChatStore(chat))
    }

    private var live: BrowserApproval? {
        chat.items.lazy.compactMap { item in if case .browser(let card) = item.content, card.id == cardId { card } else { nil } }.first
    }

    var body: some View {
        let card = (live ?? shown).map(store.resolved)
        Page(title: card.map(Self.pageTitle) ?? "Needs your approval", subtitle: card.map { "\($0.asker) · browser\($0.isAboutMoney ? " step" : "")" } ?? chatRef.title, content: {
            if let card {
                content(card)
                if let state = state(card) { AnswerStatusBanner(state: state, computer: store.computer.name).padding(.top, 14) }
            } else {
                NothingWaits(chat: chat, message: "This card was answered, or has expired.")
            }
        }, footer: {
            if let card { footer(card) }
        })
        .onAppear { if opens { store.connect(chat, on: .approvals(.browser(chatRef, id: cardId))) } }
        .onChange(of: live, initial: true) { _, now in if let now { shown = now } }
    }

    static func pageTitle(_ card: BrowserApproval) -> String {
        card.isVault ? "Vault request" : card.isAboutMoney ? "Payment" : "Needs your approval"
    }

    private func state(_ card: BrowserApproval) -> AnswerState? {
        if let state = store.state(card) { return state }
        if card.needsDesktop { return .needsDesktop }
        if store.computer.status != .online { return .linkLost }
        if !store.computer.canControl { return .readOnly }
        if shown != nil, live == nil { return .gone }
        return nil
    }

    @ViewBuilder private func content(_ card: BrowserApproval) -> some View {
        head(card)
        let facts = card.facts.isEmpty ? [
            ApprovalRequest.Fact(icon: IconName.globe.rawValue, title: "Site", value: HiddenText.plain(HiddenText.label(card.site))),
            ApprovalRequest.Fact(icon: IconName.bot.rawValue, title: "Asked by", value: card.asker),
        ] : card.facts
        FactGroup(facts: facts).padding(.top, card.amount == nil && card.isAboutMoney ? 18 : 16)
        ForEach(Array(card.lines.enumerated()), id: \.offset) { _, line in
            MarkedText(segments: HiddenText.segments(line)).type(.labelRegular, Tone.soft).fixedSize(horizontal: false, vertical: true).padding(.top, 18)
        }
        if let purpose = card.purpose {
            PartLabel(text: "Why \(card.asker) asks").padding(.top, card.isAboutMoney ? 18 : 14)
            MarkedText(segments: HiddenText.segments(purpose))
                .type(card.isAboutMoney ? .labelRegular : .body, Tone.soft)
                .fixedSize(horizontal: false, vertical: true).padding(.top, 8)
        }
        if card.isVault {
            Banner(icon: .shieldAlert, title: "Check the site name", subtitle: "A copied page can look the same.", style: .warning).padding(.top, 16)
        }
        if !card.answerable || card.isAboutMoney {
            let reason = card.readOnlyReason ?? "You can deny it here."
            if card.isVault {
                RowGroup([0], id: \.self) { _ in ListRow(icon: .keyhole, title: "Only the computer can allow this", subtitle: reason, trailing: .none) }.padding(.top, 16)
            } else {
                Banner(icon: .keyhole, title: "Approve it on the computer", subtitle: reason, style: .info).padding(.top, 16)
            }
        }
        if card.isCut, card.answerable, !card.isAboutMoney {
            Banner(icon: .keyhole, title: "Allow once is off", subtitle: "Read it all on the computer.", style: .warning).padding(.top, 16)
        }
        if !store.remoteApprovals || !store.browserApprovals {
            Banner(icon: .keyhole, title: "Answering from here is off", subtitle: "Turn on Remote approvals in zptah.", style: .warning).padding(.top, 16)
        }
        if card.waitingBehind > 0 { Text("\(card.waitingBehind) more waiting.").type(.meta, Tone.muted).padding(.top, 16) }
    }

    @ViewBuilder private func head(_ card: BrowserApproval) -> some View {
        if let amount = card.amount {
            VStack(spacing: 4) {
                Text("Amount on the page").type(.meta, Tone.muted)
                Text(amount).type(.display)
                if let period = card.period { Text(period).type(.meta, Tone.muted) }
                StatusPill(text: "Payment", style: .danger)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 20)
            .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
            .accessibilityElement(children: .combine)
        } else if card.isAboutMoney {
            RequestTitle(icon: card.isVault ? .key : .card, color: Tone.danger, fill: Tone.dangerFill, title: HiddenText.label(card.headline), subtitle: card.isVault ? "On a site it was not saved for" : HiddenText.line(card.site))
        } else {
            VStack(spacing: 0) {
                Icon(.globe, size: 28).foregroundStyle(Tone.accent).frame(width: 64, height: 64).background(Tone.accentFill, in: Circle())
                MarkedText(segments: HiddenText.label(card.headline)).type(.title).multilineTextAlignment(.center).padding(.top, 16).accessibilityAddTraits(.isHeader)
                if let risk = card.risk {
                    StatusPill(text: risk.label, style: risk == .low ? .info : risk.pill).padding(.top, 6)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 11)
        }
    }

    @ViewBuilder private func footer(_ card: BrowserApproval) -> some View {
        let answers = store.answers(for: card)
        let done = store.state(card)?.locks ?? false
        if !answers.isEmpty, !done, live != nil {
            ActionFooter {
                if answers == [.deny] {
                    Button(card.amount == nil ? card.deny : "Deny payment") { answer(card, .deny) }.buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
                    Button("Leave it for the computer") { dismiss() }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                } else {
                    Button(card.allowOnce) { answer(card, .allowOnce) }.buttonStyle(PillButtonStyle(height: 50))
                    if answers.contains(.allowConversation), let label = card.allowConversation {
                        Button(label) { answer(card, .allowConversation) }.buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
                    }
                    Button(card.deny) { answer(card, .deny) }.buttonStyle(PillButtonStyle(variant: .destructive, height: 50))
                }
            }
            .armed(for: AppStore.key(card))
        }
    }

    private func answer(_ card: BrowserApproval, _ answer: ApprovalPolicy.BrowserAnswer) {
        Task {
            await store.answer(card, with: answer)
            if store.state(card) == nil { dismiss() }
        }
    }
}

/// The card in the chat: all of what is asked and where, the two plain answers, and the way to the full page. Whoever
/// can allow it here has read it here.
struct BrowserCardView: View {
    let store: AppStore
    let card: BrowserApproval

    var body: some View {
        let card = store.resolved(card)
        let answers = store.answers(for: card)
        VStack(alignment: .leading, spacing: 14) {
            Button { store.path.append(.approvals(.browser(card.chat, id: card.id))) } label: {
                HStack(spacing: 10) {
                    Icon(card.isAboutMoney ? .card : .globe, size: 20)
                        .foregroundStyle(card.isAboutMoney ? Tone.danger : Tone.accent)
                        .frame(width: 40, height: 40)
                        .background(card.isAboutMoney ? Tone.dangerFill : Tone.accentFill, in: Circle())
                    VStack(alignment: .leading, spacing: 0) {
                        MarkedText(segments: HiddenText.label(card.headline)).type(.headline).fixedSize(horizontal: false, vertical: true)
                        if !card.site.isEmpty { MarkedText(segments: HiddenText.label(card.site)).type(.caption, Tone.muted).fixedSize(horizontal: false, vertical: true) }
                    }
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    Icon(.chevronRight, size: 18).foregroundStyle(Tone.faint)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .accessibilityHint("Shows the whole card")
            ForEach(Array(card.lines.enumerated()), id: \.offset) { _, line in
                MarkedText(segments: HiddenText.segments(line)).type(.labelRegular, Tone.soft).fixedSize(horizontal: false, vertical: true)
            }
            if let purpose = card.purpose {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Why \(card.asker) asks").type(.metaMedium, Tone.muted)
                    MarkedText(segments: HiddenText.segments(purpose)).type(.labelRegular, Tone.soft).fixedSize(horizontal: false, vertical: true)
                }
                .accessibilityElement(children: .combine)
            }
            if card.needsDesktop {
                Text("Allow this one on the computer. You can still deny it here.").type(.meta, Tone.warning)
            } else if let reason = card.readOnlyReason, !card.answerable {
                Text(reason).type(.meta, Tone.muted)
            } else if card.isCut {
                Text("Allow once is off: read it all on the computer. You can deny it here.").type(.meta, Tone.muted)
            }
            if let state = store.state(card), state.locks {
                AnswerStatusBanner(state: state, computer: store.computer.name)
            } else if !answers.isEmpty {
                HStack(spacing: 9) {
                    Button(card.deny) { Task { await store.answer(card, with: .deny) } }.buttonStyle(PillButtonStyle(variant: .secondary))
                    if answers.contains(.allowOnce) {
                        Button(card.allowOnce) { Task { await store.answer(card, with: .allowOnce) } }.buttonStyle(PillButtonStyle())
                    }
                }
                .armed(for: AppStore.key(card))
            }
        }
        .padding(17)
        .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
    }
}
