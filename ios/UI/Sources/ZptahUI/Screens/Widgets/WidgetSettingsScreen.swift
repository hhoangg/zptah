import SwiftUI
import ZptahGroup

/// What S288 shows of this phone.
public struct WidgetSettings: Equatable, Sendable {
    /// The rows of the Live Activity (5.5).
    public struct LiveActivity: Equatable, Sendable {
        public var shown: Bool
        public var which: String

        public init(shown: Bool, which: String) {
            self.shown = shown
            self.which = which
        }
    }

    public var options: WidgetOptions
    public var computers: [WidgetPaired]
    /// The Monos that can be picked for quick messages.
    public var monos: [WidgetMono]
    public var refreshedAt: Date?
    public var liveActivity: LiveActivity?

    public init(options: WidgetOptions, computers: [WidgetPaired], monos: [WidgetMono], refreshedAt: Date?, liveActivity: LiveActivity? = nil) {
        self.options = options
        self.computers = computers
        self.monos = monos
        self.refreshedAt = refreshedAt
        self.liveActivity = liveActivity
    }
}

@MainActor public protocol WidgetSettingsBackend: Backend {
    /// `nil` when this build has no app group, so there is nothing to set.
    func widgetSettings() -> WidgetSettings?
    /// Keeps the choice, takes what was turned off out of the kept state and redraws the widgets.
    func setWidgetOptions(_ options: WidgetOptions)
    /// Off ends the running ones.
    func setLiveActivities(_ on: Bool)
    func refreshWidgets() async
}

/// S288 what widgets show and where it comes from.
struct WidgetSettingsScreen: View {
    /// The switches above are for widgets and Live Activity; no notification code reads them.
    static let privacyNote = "Widgets never show message text or what an approval says. Notifications follow Show Previews in iOS Settings."

    let store: AppStore
    @State private var settings: WidgetSettings?
    @State private var loaded = false
    @State private var refreshing = false

    private var backend: (any WidgetSettingsBackend)? { store.backend as? any WidgetSettingsBackend }

    var body: some View {
        Page(title: "Widgets and Live Activity", subtitle: "This phone") {
            if let settings {
                content(settings)
            } else if loaded {
                Text("Widgets need the app group, which this build does not have.").type(.meta, Tone.muted).padding(.horizontal, Metric.margin)
            }
        }
        .onAppear { load() }
    }

    private func load() {
        settings = backend?.widgetSettings()
        loaded = true
    }

    private func change(_ edit: (inout WidgetOptions) -> Void) {
        guard var options = settings?.options else { return }
        edit(&options)
        backend?.setWidgetOptions(options)
        load()
    }

    private func content(_ settings: WidgetSettings) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let activity = settings.liveActivity {
                SectionLabel(title: "Live Activity")
                VStack(spacing: 0) {
                    SwitchRow(icon: .bolt, title: "Show running sessions", subtitle: "Lock screen and Dynamic Island", isOn: Binding(get: { activity.shown }, set: { on in
                        backend?.setLiveActivities(on)
                        load()
                    }))
                    RowDivider()
                    // Only turns started here get one; there is nothing to pick.
                    ListRow(icon: .terminal, title: "Which sessions", value: activity.which, trailing: .none)
                }
                .modifier(Grouped())
            }
            SectionLabel(title: "What they show").padding(.top, settings.liveActivity == nil ? 0 : 14)
            VStack(spacing: 0) {
                SwitchRow(icon: .eye, title: "Names and text", subtitle: "Off shows only counts",
                          isOn: Binding(get: { settings.options.namesAndText }, set: { on in change { $0.namesAndText = on } }))
                RowDivider()
                SwitchRow(icon: .keyhole, title: "Hide while locked", subtitle: "Lock screen shows no names",
                          isOn: Binding(get: { settings.options.hideWhileLocked }, set: { on in change { $0.hideWhileLocked = on } }))
            }
            .modifier(Grouped())
            Text(Self.privacyNote).type(.meta, Tone.muted).padding(.top, 8)
            SectionLabel(title: "Where the data comes from").padding(.top, 14)
            VStack(spacing: 0) {
                ForEach(settings.computers) { computer in
                    SwitchRow(icon: computer.server ? .server : .computer, title: computer.name, isOn: Binding(
                        get: { !settings.options.hiddenComputers.contains(computer.id) },
                        set: { on in
                            change {
                                $0.hiddenComputers.removeAll { $0 == computer.id }
                                if !on { $0.hiddenComputers.append(computer.id) }
                            }
                        }
                    ))
                    RowDivider()
                }
                Button { store.path.append(.preferences(.widgetMonos)) } label: {
                    ListRow(icon: .bot, title: "Monos for quick messages", value: "\(WidgetMonosScreen.chosen(settings).count)")
                }
                .buttonStyle(RowButtonStyle())
            }
            .modifier(Grouped())
            Button {
                refreshing = true
                Task {
                    await backend?.refreshWidgets()
                    load()
                    refreshing = false
                }
            } label: {
                ListRow(icon: .refresh, title: "Refresh widgets now", value: refreshing ? "…" : settings.refreshedAt.map { $0.formatted(date: .omitted, time: .shortened) } ?? "", trailing: .none)
            }
            .buttonStyle(RowButtonStyle())
            .disabled(refreshing)
            .modifier(Grouped())
            .padding(.top, 14)
        }
    }
}

/// Which Monos the quick message widgets offer, at most four.
struct WidgetMonosScreen: View {
    let store: AppStore
    @State private var settings: WidgetSettings?

    private var backend: (any WidgetSettingsBackend)? { store.backend as? any WidgetSettingsBackend }

    /// The ones the widgets draw: the person's, or the first four.
    static func chosen(_ settings: WidgetSettings) -> [String] {
        let known = settings.options.monos.filter { id in settings.monos.contains { $0.id == id } }
        return Array((known.isEmpty ? settings.monos.map(\.id) : known).prefix(4))
    }

    var body: some View {
        Page(title: "Quick messages", subtitle: "Up to four Monos") {
            if let settings, !settings.monos.isEmpty {
                RowGroup(settings.monos) { mono in
                    let chosen = Self.chosen(settings)
                    let on = chosen.contains(mono.id)
                    Button { toggle(mono.id, in: settings) } label: {
                        ListRow(icon: .bot, title: mono.name, trailing: .check(on))
                    }
                    .buttonStyle(RowButtonStyle())
                    // One stays chosen, and no fifth.
                    .disabled(on ? chosen.count == 1 : chosen.count == 4)
                }
            } else {
                Text("The computer shown in widgets has no Monos yet.").type(.meta, Tone.muted).padding(.horizontal, Metric.margin)
            }
        }
        .onAppear { settings = backend?.widgetSettings() }
    }

    private func toggle(_ id: String, in current: WidgetSettings) {
        var options = current.options
        var chosen = Self.chosen(current)
        if let at = chosen.firstIndex(of: id) { chosen.remove(at: at) } else { chosen.append(id) }
        options.monos = chosen
        backend?.setWidgetOptions(options)
        settings = backend?.widgetSettings()
    }
}
