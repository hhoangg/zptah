import SwiftUI
import WidgetKit

@main
struct ZptahWidgets: WidgetBundle {
    var body: some Widget {
        OpenAppWidget()
        TurnLiveActivity()
    }
}

struct OpenAppWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "open", provider: OpenAppProvider()) { _ in
            Text("Open zptah").containerBackground(.black, for: .widget)
        }
        .configurationDisplayName("zptah")
        .description("Opens zptah.")
    }
}

struct OpenAppEntry: TimelineEntry { let date: Date }

struct OpenAppProvider: TimelineProvider {
    func placeholder(in context: Context) -> OpenAppEntry { OpenAppEntry(date: .now) }
    func getSnapshot(in context: Context, completion: @escaping (OpenAppEntry) -> Void) { completion(OpenAppEntry(date: .now)) }
    func getTimeline(in context: Context, completion: @escaping (Timeline<OpenAppEntry>) -> Void) {
        completion(Timeline(entries: [OpenAppEntry(date: .now)], policy: .never))
    }
}
