import SwiftUI

/// The pages of part 4.7 computer settings. Add the page to `ComputerSettingsDestination`; nothing outside this folder changes.
public enum ComputerSettingsRoute: Hashable, Sendable {
    case overview
    case devices
    case usage
    case update
    case bugReport
    case bugPreview
    /// Slack, Dot and trusted sites (S87).
    case connections
    case defaultModel
    /// S212, the sample app only.
    case selectionNotices
}

struct ComputerSettingsDestination: View {
    let store: AppStore
    let route: ComputerSettingsRoute

    var body: some View {
        switch route {
        case .overview: ComputerOverviewScreen(store: store)
        case .devices: DevicesScreen(store: store)
        case .usage: UsageScreen(store: store)
        case .update: UpdateScreen(store: store)
        case .bugReport: BugReportScreen(store: store)
        case .bugPreview: BugPreviewScreen(store: store)
        case .connections: IntegrationsScreen(store: store)
        case .defaultModel: DefaultModelScreen(store: store)
        case .selectionNotices: SelectionNoticesScreen(store: store)
        }
    }
}

/// A group of rows that are not a list of data.
struct SettingsCard<Content: View>: View {
    var fill: Color = Tone.surface
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 0) { content }.modifier(Grouped(fill: fill))
    }
}

/// A row that does something.
struct SettingsAction: View {
    let icon: IconName
    let title: String
    var subtitle: String?
    var value: String?
    var valueColor: Color = Tone.muted
    var color: Color = Tone.text
    var pill: (text: String, style: StatusPill.Style)?
    var trailing: ListRow.Trailing = .chevron
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ListRow(icon: icon, title: title, subtitle: subtitle, value: value, valueColor: valueColor, iconColor: color, titleColor: color, pill: pill, trailing: trailing)
        }
        .buttonStyle(RowButtonStyle())
    }
}
