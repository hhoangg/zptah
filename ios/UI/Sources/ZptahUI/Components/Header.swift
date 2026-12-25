import SwiftUI

/// The floating header of the tab screens: which computer, search, new session.
struct WorkspaceHeader: View {
    let computer: Computer
    let onSwitch: () -> Void
    let onSearch: () -> Void
    let onCompose: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            Button(action: onSwitch) {
                HStack(spacing: 8) {
                    Circle().fill(computer.status.color).frame(width: 8, height: 8)
                    Text(computer.name).type(.label).lineLimit(1)
                    if computer.status != .online { Text(computer.status.label).type(.meta, computer.status.color).lineLimit(1) }
                    Icon(.chevronDown, size: 16).foregroundStyle(Tone.muted)
                }
                .padding(.leading, 15)
                .padding(.trailing, 13)
                .frame(height: 40)
                .contentShape(Capsule())
            }
            .buttonStyle(GlassButtonStyle(shape: Capsule()))
            .padding(.vertical, 2)
            .padding(.trailing, 6)
            .contentShape(Rectangle())
            .accessibilityLabel("Computer: \(computer.name), \(computer.status.label)")
            .accessibilityHint("Switches to another computer")
            // No space of its own around the gap, so a long state still fits beside the two buttons.
            Spacer(minLength: 0)
            HStack(spacing: 8) {
                GlassIconButton(icon: .search, label: "Search", action: onSearch)
                GlassIconButton(icon: .compose, label: "New session", action: onCompose)
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .padding(.horizontal, Metric.margin)
        .frame(height: Metric.headerHeight)
    }
}

/// The floating header of a page on top of the tabs: back, title, one action.
public struct PageHeader: View {
    let title: String
    var subtitle: String?
    var action: (icon: IconName, label: String, run: () -> Void)?
    /// In place of leaving the page, for a screen that nothing is under.
    var back: (() -> Void)?
    @Environment(\.dismiss) private var dismiss

    public init(title: String, subtitle: String? = nil) {
        self.title = title
        self.subtitle = subtitle
    }

    init(title: String, subtitle: String? = nil, action: (icon: IconName, label: String, run: () -> Void)? = nil, back: (() -> Void)? = nil) {
        self.title = title
        self.subtitle = subtitle
        self.action = action
        self.back = back
    }

    public var body: some View {
        HStack(spacing: 8) {
            GlassIconButton(icon: .chevronLeft, label: "Back", iconSize: 26) { if let back { back() } else { dismiss() } }
            VStack(spacing: 0) {
                Text(title).type(.headline).lineLimit(1)
                if let subtitle { Text(subtitle).type(.caption, Tone.muted).lineLimit(1) }
            }
            .frame(maxWidth: .infinity)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            if let action {
                GlassIconButton(icon: action.icon, label: action.label, action: action.run)
            } else {
                Color.clear.frame(width: Metric.touch, height: Metric.touch)
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
        .padding(.horizontal, Metric.margin)
        .frame(height: 52)
    }
}
