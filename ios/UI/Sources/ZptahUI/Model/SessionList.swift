import Foundation

/// The Sessions page: which sessions a filter keeps, and the groups they are shown in.
public struct SessionFilter: Hashable, Sendable {
    public var project: String?
    public var workingOnly = false
    /// Agents left out of the list.
    public var hiddenAgents: Set<String> = []

    public init(project: String? = nil, workingOnly: Bool = false, hiddenAgents: Set<String> = []) {
        self.hiddenAgents = hiddenAgents
        self.project = project
        self.workingOnly = workingOnly
    }

    public var isEmpty: Bool { project == nil && !workingOnly && hiddenAgents.isEmpty }

    func keeps(_ session: SessionSummary) -> Bool {
        (project == nil || session.project == project) && (!workingOnly || session.status == .working)
            && !(session.agent.map(hiddenAgents.contains) ?? false)
    }
}

struct SessionSection: Identifiable, Hashable {
    let id: String
    let title: String
    /// Stays whole when the title is cut ("· folder").
    var suffix: String?
    let count: String?
    let sessions: [SessionSummary]
}

enum SessionList {
    /// First what waits for the user, then each folder, then the rest by day. A session is shown once.
    static func sections(_ sessions: [SessionSummary], folders: [SessionFolder], filter: SessionFilter, now: Date, calendar: Calendar = .current) -> [SessionSection] {
        var rest = sessions.filter(filter.keeps).sorted { $0.at > $1.at }
        var sections: [SessionSection] = []

        func take(_ id: String, _ title: String, suffix: String? = nil, total: Int? = nil, count: ((Int) -> String)? = nil, where matches: (SessionSummary) -> Bool) {
            let taken = rest.filter(matches)
            guard !taken.isEmpty else { return }
            rest.removeAll(where: matches)
            sections.append(SessionSection(id: id, title: title, suffix: suffix, count: count?(total ?? taken.count), sessions: taken))
        }

        take("needs-you", "Needs you") { $0.status == .needsYou }
        for folder in folders {
            let ids = Set(folder.sessionIds)
            take("folder:\(folder.id)", folder.name, suffix: "· folder", total: filter.isEmpty ? folder.total : nil, count: { Format.plural($0, "session") }) { ids.contains($0.id) }
        }
        take("today", "Today") { calendar.isDate($0.at, inSameDayAs: now) || $0.at > now }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now) {
            take("yesterday", "Yesterday") { calendar.isDate($0.at, inSameDayAs: yesterday) }
        }
        take("earlier", "Earlier") { _ in true }
        return sections
    }
}
