import SwiftUI

/// S02 Sessions, with the empty list (S14), a swiped row (S192), a filter that finds nothing (S194) and a long list
/// (S195).
struct SessionsScreen: View {
    let store: AppStore
    let topRequest: Int

    var body: some View {
        let now = store.clock()
        let filter = store.sessionFilter
        let project = store.projectList.first { $0.name == filter.project }
        let older = project.flatMap { store.olderSessions[$0.id] }
        let listed = Set(store.sessions.map(\.id))
        let all = store.sessions + (older?.sessions.filter { !listed.contains($0.id) } ?? [])
        let sections = SessionList.sections(all, folders: store.folders, filter: filter, now: now)
        TabScreen(store: store, title: "Sessions", topRequest: topRequest) {
            ConnectionBanner(store: store)
            if !store.loaded {
                RowGroup(Array(0..<7), id: \.self) { _ in SkeletonRow() }.padding(.top, 14).accessibilityElement(children: .ignore).accessibilityLabel("Loading sessions")
            } else {
                chips.padding(.top, 14)
                if store.sessions.isEmpty {
                    empty
                } else if sections.isEmpty {
                    noMatch
                } else {
                    ForEach(sections) { section in
                        SectionLabel(title: section.title, suffix: section.suffix, link: section.count, action: folderAction(section.id))
                            .padding(.top, section.id == sections.first?.id ? 12 : 9)
                        RowGroup(section.sessions) { session in row(session, now: now) }
                    }
                    if store.swipedSession != nil {
                        Text("Swipe a session to archive or delete it. Hold it for every action.")
                            .type(.meta, Tone.muted).padding(.top, 14)
                    }
                    if let project { more(project, older) }
                    else if store.showsStateGallery { loadingMore; failedMore {} }
                }
            }
        }
        .onAppear {
            if store.sessionFilter.hiddenAgents.isEmpty { store.sessionFilter.hiddenAgents = store.marks.hiddenAgents }
        }
    }

    private var chips: some View {
        let filter = store.sessionFilter
        return ChipRow {
            // A second tap on All opens the whole filter.
            FilterChip(label: "All", isSelected: filter.project == nil && !filter.workingOnly) {
                if filter.project == nil && !filter.workingOnly {
                    store.sessionSheet = .filter
                } else {
                    store.sessionFilter.project = nil
                    store.sessionFilter.workingOnly = false
                }
            }
            .accessibilityHint("Shows all sessions; tap again for more filters")
            // Until one is picked, the chip names the computer's first project.
            let first = store.sessions.isEmpty ? nil : store.projectList.first?.name ?? store.sessions.max(by: { $0.at < $1.at })?.project
            FilterChip(label: filter.project ?? first ?? "Project", isSelected: filter.project != nil, opensList: true) { store.sessionSheet = .project }
                .accessibilityHint("Chooses a project")
            FilterChip(label: "Working now", isSelected: filter.workingOnly) { store.sessionFilter.workingOnly.toggle() }
        }
    }

    private func row(_ session: SessionSummary, now: Date) -> some View {
        SwipeRow(
            id: session.id, open: Binding(get: { store.swipedSession }, set: { store.swipedSession = $0 }),
            enabled: store.canAnswerNow && store.sessionsBackend != nil,
            onArchive: { store.sessionSheet = .archive(session) },
            onDelete: session.isCloud ? nil : { store.sessionSheet = .delete(session) }
        ) {
            SessionRow(session: session, now: now)
                .contentShape(Rectangle())
                .onTapGesture {
                    if store.swipedSession != nil { withAnimation { store.swipedSession = nil } } else { store.open(session.chat) }
                }
                .onLongPressGesture { if store.sessionsBackend != nil { store.sessionSheet = .actions(session) } }
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { store.open(session.chat) }
                .accessibilityAction(named: "All actions") { store.sessionSheet = .actions(session) }
        }
    }

    private var empty: some View {
        VStack(spacing: 0) {
            EmptyState(icon: .terminal, title: "No sessions yet", message: "Start one here and it runs on your computer.")
            if store.canAnswerNow {
                Button { store.path.append(.sessions(.new)) } label: { HStack(spacing: 8) { Icon(.add, size: 18); Text("New session") } }
                    .buttonStyle(PillButtonStyle(height: 50))
                    .padding(.top, 28)
            }
            if !store.projects.isEmpty {
                Button("Show another project") { store.sessionSheet = .project }
                    .buttonStyle(PillButtonStyle(variant: .ghost))
                    .padding(.top, 10)
            }
        }
        .padding(.top, 50)
    }

    private var noMatch: some View {
        VStack(spacing: 0) {
            EmptyState(icon: .filter, title: "No sessions match the filter", message: noMatchMessage)
            Button("Show all sessions") {
                store.sessionFilter = SessionFilter()
                store.marks.hiddenAgents = []
            }
            .buttonStyle(PillButtonStyle(variant: .secondary, height: 50))
            .padding(.top, 24)
        }
        .padding(.top, 33)
    }

    private var noMatchMessage: String {
        let filter = store.sessionFilter
        let place = filter.project.map { "Nothing in \($0)" } ?? "Nothing"
        return filter.workingOnly ? "\(place) is working right now." : "\(place) is shown with this filter."
    }

    /// The count on a folder's label opens what can be done with the folder.
    private func folderAction(_ section: String) -> (() -> Void)? {
        guard section.hasPrefix("folder:"), store.canAnswerNow, store.sessionsBackend != nil,
              let folder = store.folders.first(where: { "folder:\($0.id)" == section }) else { return nil }
        return { store.sessionSheet = .folder(folder) }
    }

    @ViewBuilder private func more(_ project: ProjectSummary, _ older: OlderSessions?) -> some View {
        if older?.failed == true {
            failedMore { Task { await store.sessionsBackend?.loadOlder(project) } }
        } else if store.sessionsBackend != nil, older?.hasMore != false, !store.sessionFilter.workingOnly {
            loadingMore.task(id: "\(project.id)/\(older?.offset ?? 0)") { await store.sessionsBackend?.loadOlder(project) }
        }
    }

    private var loadingMore: some View {
        HStack(spacing: 6) {
            Spinner(size: 16)
            Text("Loading more").type(.meta)
        }
        .foregroundStyle(Tone.muted)
        .frame(maxWidth: .infinity, minHeight: 24)
        .padding(.top, 14)
        .accessibilityElement(children: .combine)
    }

    private func failedMore(_ retry: @escaping () -> Void) -> some View {
        Button(action: retry) {
            Banner(icon: .warning, title: "Could not load more", subtitle: "Check the connection.", style: .danger, action: "Retry")
        }
        .buttonStyle(PressableStyle())
        .padding(.top, 10)
    }
}
