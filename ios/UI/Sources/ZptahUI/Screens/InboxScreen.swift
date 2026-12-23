import SwiftUI

/// S03 Inbox, with nothing waiting (S15).
struct InboxScreen: View {
    enum Filter: CaseIterable { case all, approvals, questions }

    let store: AppStore
    let topRequest: Int
    @State private var filter = Filter.all
    @State private var alwaysChat: ChatStore?

    var body: some View {
        let now = store.clock()
        let items = Self.filtered(store.inbox, filter)
        TabScreen(store: store, title: "Inbox", topRequest: topRequest) {
            ConnectionBanner(store: store)
            if store.loaded {
                ChipRow {
                    FilterChip(label: "Needs you · \(store.inbox.count)", isSelected: filter == .all) { filter = .all }
                    FilterChip(label: "Approvals", isSelected: filter == .approvals) { filter = .approvals }
                    FilterChip(label: "Questions", isSelected: filter == .questions) { filter = .questions }
                }
                .padding(.top, 14)
                .padding(.bottom, 2)
            }
            ForEach(items) { item in
                Group {
                    switch item {
                    case .approval(let request):
                        let request = store.resolved(request)
                        ApprovalCard(
                            request: request, now: now, answers: store.answers(for: request), canControl: store.computer.canControl,
                            onDetails: { store.path.append(.approvals(.request(request.chat, id: request.id))) },
                            onAlways: { alwaysChat = ChatStore(request.chat); alwaysChat?.sheet = .alwaysAllow(request) }
                        ) { answer in
                            Task { await store.answer(request, with: answer) }
                        }
                    case .waiting(let waiting):
                        RowGroup([waiting], id: \.self) { waiting in
                            Button {
                                store.path.append(.approvals(waiting.kind == .question ? .question(waiting.chat) : .request(waiting.chat, id: nil)))
                            } label: {
                                ListRow(icon: waiting.kind == .question ? .chat : .shield, title: waiting.title, subtitle: waiting.subtitle)
                            }
                            .buttonStyle(RowButtonStyle())
                        }
                    }
                }
                .padding(.top, 10)
            }
            if items.isEmpty, store.loaded {
                EmptyState(icon: .success, iconColor: Tone.success, title: "You're all caught up", message: "Approvals and questions from your Monos and sessions land here.").padding(.top, 20)
                if !store.lookBack.isEmpty {
                    PartLabel(text: "Look back").padding(.top, 30)
                    RowGroup(store.lookBack, id: \.self) { entry in
                        Button { store.path.append(.upcoming(entry.title)) } label: {
                            ListRow(icon: IconName(rawValue: entry.icon) ?? .info, title: entry.title, subtitle: entry.subtitle, trailing: .none)
                        }
                        .buttonStyle(RowButtonStyle())
                    }
                    .padding(.top, 8)
                }
            }
        }
        .animation(.easeOut(duration: 0.2), value: store.inbox)
        .bottomSheet(item: Binding(get: { alwaysChat?.sheet }, set: { if $0 == nil { alwaysChat = nil } }), height: ChatSheetView.height) { sheet in
            if let alwaysChat { ChatSheetView(store: store, chat: alwaysChat, sheet: sheet) { self.alwaysChat = nil } }
        }
    }

    static func filtered(_ items: [InboxItem], _ filter: Filter) -> [InboxItem] {
        switch filter {
        case .all: items
        case .approvals: items.filter { !$0.isQuestion }
        case .questions: items.filter(\.isQuestion)
        }
    }
}
