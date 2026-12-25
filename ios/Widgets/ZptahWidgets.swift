import AppIntents
import SwiftUI
import WidgetKit
import ZptahShared
import ZptahUI

/// The home and lock screen widgets (5.4). They read the state the app keeps in the app group, show it with its age,
/// and only open the app: nothing here answers an approval or sends anything.
@main
struct ZptahWidgets: WidgetBundle {
    var body: some Widget {
        RunningWidget()
        NeedsYouWidget()
        MessageWidget()
        OverviewWidget()
        TurnLiveActivity()
    }
}

// MARK: What a widget is set to (S289; iOS draws the sheet)

struct ComputerEntity: AppEntity {
    static var typeDisplayRepresentation: TypeDisplayRepresentation { "Computer" }
    static var defaultQuery: ComputerQuery { ComputerQuery() }

    var id: String
    var name: String
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

struct ComputerQuery: EntityQuery {
    private var all: [ComputerEntity] { (Kept.read().state?.paired ?? []).map { ComputerEntity(id: $0.id, name: $0.name) } }

    func entities(for identifiers: [String]) async throws -> [ComputerEntity] { all.filter { identifiers.contains($0.id) } }
    func suggestedEntities() async throws -> [ComputerEntity] { all }
}

struct MonoEntity: AppEntity {
    static var typeDisplayRepresentation: TypeDisplayRepresentation { "Mono" }
    static var defaultQuery: MonoQuery { MonoQuery() }

    var id: String
    var name: String
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

struct MonoQuery: EntityQuery {
    private var all: [MonoEntity] {
        (Kept.read().state?.computers ?? []).flatMap(\.monos).map { MonoEntity(id: $0.id, name: $0.name) }
    }

    func entities(for identifiers: [String]) async throws -> [MonoEntity] { all.filter { identifiers.contains($0.id) } }
    func suggestedEntities() async throws -> [MonoEntity] { all }
}

struct ComputerChoiceIntent: WidgetConfigurationIntent {
    static var title: LocalizedStringResource { "Computer" }

    @Parameter(title: "Computer")
    var computer: ComputerEntity?
}

struct MessageChoiceIntent: WidgetConfigurationIntent {
    static var title: LocalizedStringResource { "Computer and Monos" }

    @Parameter(title: "Computer")
    var computer: ComputerEntity?

    @Parameter(title: "Monos")
    var monos: [MonoEntity]?
}

// MARK: The kept state

struct Kept {
    /// `false` in a build without the app group: nothing is known, which is not the same as signed out.
    var readable: Bool
    var state: WidgetState?
    var options: WidgetOptions

    static func read() -> Kept {
        guard let folder = SharedFolder.app else { return Kept(readable: false, state: nil, options: WidgetOptions()) }
        let store = WidgetStore(folder: folder)
        var options = store.options()
        // One switch for widgets and Live Activities.
        options.hideWhileLocked = SharedState().hideWhileLocked
        return Kept(readable: true, state: store.state(), options: options)
    }
}

struct ZptahEntry: TimelineEntry {
    var date: Date
    var kept: Kept
    var computer: String?
    var monos: [String] = []

    static func timeline(computer: String?, monos: [String] = []) -> Timeline<ZptahEntry> {
        let kept = Kept.read()
        let entries = WidgetFace.timeline(state: kept.state, now: .now).map { ZptahEntry(date: $0, kept: kept, computer: computer, monos: monos) }
        return Timeline(entries: entries, policy: .atEnd)
    }

    static func now(computer: String? = nil, monos: [String] = []) -> ZptahEntry {
        ZptahEntry(date: .now, kept: .read(), computer: computer, monos: monos)
    }
}

struct ComputerProvider: AppIntentTimelineProvider {
    /// The gallery and the placeholder show no data of anyone.
    func placeholder(in context: Context) -> ZptahEntry { ZptahEntry(date: .now, kept: Kept(readable: false, state: nil, options: WidgetOptions())) }
    func snapshot(for configuration: ComputerChoiceIntent, in context: Context) async -> ZptahEntry { .now(computer: configuration.computer?.id) }
    func timeline(for configuration: ComputerChoiceIntent, in context: Context) async -> Timeline<ZptahEntry> {
        ZptahEntry.timeline(computer: configuration.computer?.id)
    }
}

struct MessageProvider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> ZptahEntry { ZptahEntry(date: .now, kept: Kept(readable: false, state: nil, options: WidgetOptions())) }
    func snapshot(for configuration: MessageChoiceIntent, in context: Context) async -> ZptahEntry {
        .now(computer: configuration.computer?.id, monos: configuration.monos?.map(\.id) ?? [])
    }
    func timeline(for configuration: MessageChoiceIntent, in context: Context) async -> Timeline<ZptahEntry> {
        ZptahEntry.timeline(computer: configuration.computer?.id, monos: configuration.monos?.map(\.id) ?? [])
    }
}

// MARK: Drawing

struct ZptahEntryView: View {
    let subject: WidgetSubject
    let entry: ZptahEntry
    @Environment(\.widgetFamily) private var family
    @Environment(\.redactionReasons) private var redaction

    private var shape: WidgetShape {
        switch family {
        case .systemSmall: .small
        case .systemMedium: .medium
        case .accessoryInline: .inline
        case .accessoryRectangular: .rectangular
        case .accessoryCircular: .circular
        default: .large
        }
    }

    var body: some View {
        let shape = shape
        let concealed = redaction.contains(.privacy) || (shape.onLockScreen && entry.kept.options.hideWhileLocked)
        let face: WidgetFace = entry.kept.readable
            ? .of(state: entry.kept.state, options: entry.kept.options, computer: entry.computer, now: entry.date, concealed: concealed)
            : .notRead
        let monos = entry.monos.isEmpty ? entry.kept.options.monos : entry.monos
        ZptahWidgetView(subject: subject, shape: shape, face: face, monos: monos, now: entry.date)
            .widgetURL(ZptahWidgetView.url(subject: subject, face: face, monos: monos))
            .containerBackground(for: .widget) {
                if shape == .circular { AccessoryWidgetBackground() } else if !shape.onLockScreen { Tone.background }
            }
    }
}

struct RunningWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "running", intent: ComputerChoiceIntent.self, provider: ComputerProvider()) { entry in
            ZptahEntryView(subject: .running, entry: entry)
        }
        .configurationDisplayName("Running")
        .description("The sessions at work on a computer.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge, .accessoryRectangular, .accessoryCircular])
        .contentMarginsDisabled()
    }
}

struct NeedsYouWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "needsYou", intent: ComputerChoiceIntent.self, provider: ComputerProvider()) { entry in
            ZptahEntryView(subject: .needsYou, entry: entry)
        }
        .configurationDisplayName("Needs you")
        .description("What waits for your answer.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryInline, .accessoryRectangular, .accessoryCircular])
        .contentMarginsDisabled()
    }
}

struct MessageWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "message", intent: MessageChoiceIntent.self, provider: MessageProvider()) { entry in
            ZptahEntryView(subject: .message, entry: entry)
        }
        .configurationDisplayName("Message a Mono")
        .description("Open a chat with a Mono.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryCircular])
        .contentMarginsDisabled()
    }
}

struct OverviewWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "overview", intent: ComputerChoiceIntent.self, provider: ComputerProvider()) { entry in
            ZptahEntryView(subject: .overview, entry: entry)
        }
        .configurationDisplayName("Overview")
        .description("What needs you, what runs and your Monos.")
        .supportedFamilies([.systemLarge])
        .contentMarginsDisabled()
    }
}
