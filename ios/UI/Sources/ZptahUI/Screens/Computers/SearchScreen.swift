import SwiftUI

/// S07 and S148: a search of the names this phone has.
struct SearchScreen: View {
    let store: AppStore
    @State private var query = ""
    @State private var scope = SearchResults.Scope.all
    @FocusState private var focused: Bool
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let results = SearchResults(query, scope: scope, monos: store.monos, sessions: store.sessions, projects: store.projectList)
        VStack(spacing: 0) {
            field.padding(.horizontal, Metric.margin).padding(.top, 8)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(SearchResults.Scope.allCases, id: \.self) { item in
                        FilterChip(label: item.rawValue, isSelected: scope == item) { scope = item }
                    }
                }
                .padding(.horizontal, Metric.margin)
            }
            .padding(.top, 12)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) { found(results) }
                    .padding(.horizontal, Metric.margin)
                    .padding(.bottom, 24)
            }
            .scrollDismissesKeyboard(.immediately)
            .padding(.top, 14)
        }
        .frame(maxWidth: 640)
        .frame(maxWidth: .infinity)
        .background(Tone.background.ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .swipeToGoBack()
        .accessibilityAction(.escape) { dismiss() }
        .onAppear {
            if let draft = store.searchDraft { query = draft }
            focused = true
        }
    }

    private var field: some View {
        HStack(spacing: 4) {
            Icon(.search, size: 20).foregroundStyle(Tone.muted).padding(.trailing, 8)
            TextField("Search", text: $query)
                .type(.body)
                .focused($focused)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
                .submitLabel(.return)
            // With nothing typed it leaves the search.
            Button { if query.isEmpty { dismiss() } else { query = "" } } label: {
                Icon(.cancelCircle, size: 20).foregroundStyle(Tone.muted).touchTarget(height: 20)
            }
            .buttonStyle(PressableStyle())
            .accessibilityLabel(query.isEmpty ? "Close search" : "Clear")
        }
        .padding(.horizontal, 14)
        .frame(minHeight: 44)
        .background(Tone.surface, in: Capsule())
        .overlay(Capsule().strokeBorder(focused ? Tone.accent : Tone.border, lineWidth: 1))
    }

    @ViewBuilder private func found(_ results: SearchResults) -> some View {
        let now = store.clock()
        if results.isEmpty {
            if query.trimmingCharacters(in: .whitespaces).isEmpty {
                Text("Search looks at names of projects, Monos, sessions and settings.").type(.meta, Tone.muted).padding(.top, 8)
            } else {
                EmptyState(icon: .search, iconColor: Tone.muted, title: "Nothing matches “\(query)”", message: "Search looks at names of projects, Monos, sessions and settings.")
                    .padding(.top, 26)
            }
        }
        if !results.monos.isEmpty {
            SectionLabel(title: "Monos")
            RowGroup(results.monos) { mono in
                Button { store.open(mono.chat) } label: { MonoRow(mono: mono, now: now, stale: true) }.buttonStyle(RowButtonStyle())
            }
            .padding(.bottom, 18)
        }
        if !results.sessions.isEmpty {
            SectionLabel(title: "Sessions")
            RowGroup(results.sessions) { session in
                Button { store.open(session.chat) } label: { SessionRow(session: Self.dated(session, now: now), now: now) }.buttonStyle(RowButtonStyle())
            }
            .padding(.bottom, 18)
        }
        if !results.projects.isEmpty {
            SectionLabel(title: "Projects")
            RowGroup(results.projects) { project in
                Button {
                    store.sessionFilter = SessionFilter(project: project.name)
                    store.tab = .sessions
                    store.path = []
                } label: {
                    ListRow(icon: .folder, title: project.name, value: Self.count(store.sessions.filter { $0.project == project.name }.count))
                }
                .buttonStyle(RowButtonStyle())
            }
            .padding(.bottom, 18)
        }
        if !results.pages.isEmpty {
            SectionLabel(title: "Go to")
            RowGroup(results.pages) { page in
                Button { store.path.append(store.settingsRoute(page.title)) } label: {
                    ListRow(icon: page.searchIcon ?? page.icon, title: page.search, value: "Settings")
                }
                .buttonStyle(RowButtonStyle())
            }
        }
    }

    private static func count(_ sessions: Int) -> String { sessions == 1 ? "1 session" : "\(sessions) sessions" }

    /// In a result the second line says when, not on which branch: "storefront · 2m ago".
    static func dated(_ session: SessionSummary, now: Date) -> SessionSummary {
        var session = session
        let age = now.timeIntervalSince(session.at)
        session.place = age < 86_400 ? "\(Format.age(session.at, now: now)) ago" : age < 6 * 86_400 ? session.at.formatted(.dateTime.weekday(.wide)) : session.at.formatted(.dateTime.day().month(.abbreviated))
        if age < 60 { session.place = "now" }
        return session
    }
}
