import SwiftUI

/// S02 Sessions, with the empty list (S14) and a filter that finds nothing (S194).
struct SessionsScreen: View {
    let store: AppStore
    let topRequest: Int
    @State private var filter = SessionFilter()
    @State private var choosesProject = false

    var body: some View {
        let now = store.clock()
        let sections = SessionList.sections(store.sessions, folders: store.folders, filter: filter, now: now)
        TabScreen(store: store, title: "Sessions", topRequest: topRequest) {
            ConnectionBanner(store: store)
            if !store.loaded {
                RowGroup(Array(0..<7), id: \.self) { _ in SkeletonRow() }.padding(.top, 14).accessibilityElement(children: .ignore).accessibilityLabel("Loading sessions")
            } else if store.sessions.isEmpty {
                EmptyState(icon: .terminal, title: "No sessions yet", message: "Start one here and it runs on your computer.").padding(.top, 80)
            } else {
                chips.padding(.top, 14)
                ForEach(sections) { section in
                    SectionLabel(title: section.title, link: section.count).padding(.top, section.id == sections.first?.id ? 12 : 9)
                    RowGroup(section.sessions) { session in
                        Button { store.open(session.chat) } label: { SessionRow(session: session, now: now) }.buttonStyle(RowButtonStyle())
                    }
                }
                if sections.isEmpty {
                    EmptyState(icon: .filter, title: "No session matches", message: "Try another filter.").padding(.top, 60)
                    Button("Show all sessions") { filter = SessionFilter() }.buttonStyle(PillButtonStyle(variant: .secondary, fillsWidth: false)).frame(maxWidth: .infinity).padding(.top, 24)
                }
            }
        }
        .bottomSheet(isPresented: $choosesProject, height: 420) {
            SheetScaffold(title: "Project", onDone: { choosesProject = false }) {
                RowGroup([nil] + store.projects.map(Optional.some), id: \.self) { project in
                    Button {
                        filter.project = project
                        choosesProject = false
                    } label: {
                        ListRow(icon: project == nil ? .layers : .folder, title: project ?? "All projects", trailing: .check(filter.project == project))
                    }
                    .buttonStyle(RowButtonStyle())
                }
            }
            .presentationDetents([.medium, .large])
        }
    }

    private var chips: some View {
        ChipRow {
            FilterChip(label: "All", isSelected: filter.isEmpty) { filter = SessionFilter() }
            if let project = filter.project ?? store.sessions.max(by: { $0.at < $1.at })?.project {
                FilterChip(label: project, isSelected: filter.project != nil, opensList: true) { choosesProject = true }
                    .accessibilityHint("Chooses a project")
            }
            FilterChip(label: "Working now", isSelected: filter.workingOnly) { filter.workingOnly.toggle() }
        }
    }
}
