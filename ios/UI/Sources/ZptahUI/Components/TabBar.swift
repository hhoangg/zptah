import SwiftUI

/// The floating tab bar of Home, Sessions, Inbox and Settings.
struct FloatingTabBar: View {
    @Binding var selection: AppStore.Tab
    /// The text of the Inbox badge.
    let badge: String?
    /// The tab that is already open was tapped: go back to its top.
    let onReselect: (AppStore.Tab) -> Void

    var body: some View {
        HStack(spacing: 0) {
            ForEach(AppStore.Tab.allCases, id: \.self) { tab in
                Button {
                    if selection == tab { onReselect(tab) } else { selection = tab }
                } label: {
                    TabLabel(tab: tab, badge: tab == .inbox ? badge : nil, isSelected: selection == tab)
                }
                .buttonStyle(TabButtonStyle(isSelected: selection == tab))
                .accessibilityLabel(tab.title)
                .accessibilityValue(tab == .inbox && badge != nil ? "\(badge ?? "") waiting" : "")
                .accessibilityAddTraits(selection == tab ? [.isSelected] : [])
                .accessibilityShowsLargeContentViewer { Text(tab.title) }
            }
        }
        .padding(4)
        .frame(height: Metric.tabBarHeight)
        .frame(maxWidth: 480)
        .glass(Capsule(), elevation: .bar)
        // The bar keeps its size: at larger text sizes a long press shows the label big.
        .dynamicTypeSize(...DynamicTypeSize.large)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isTabBar)
        .padding(.horizontal, Metric.margin)
        .padding(.bottom, Metric.tabBarBottom)
    }

    private struct TabLabel: View {
        let tab: AppStore.Tab
        let badge: String?
        let isSelected: Bool

        var body: some View {
            VStack(spacing: 3) {
                Icon(tab.icon, size: 24)
                    .overlay(alignment: .topLeading) {
                        if let badge {
                            // Grows to the right from the top right of the icon.
                            Text(badge)
                                .type(.micro, Tone.onBadge)
                                .padding(.horizontal, 5.5)
                                .padding(.vertical, 1)
                                .background(Tone.badge, in: Capsule())
                                .fixedSize()
                                .offset(x: 13, y: -4)
                        }
                    }
                Text(tab.title).type(.micro, isSelected ? Tone.accent : Tone.text)
            }
            .foregroundStyle(isSelected ? Tone.accent : Tone.text)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Capsule())
        }
    }

    private struct TabButtonStyle: ButtonStyle {
        let isSelected: Bool
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .background(isSelected ? Tone.glassSelected : configuration.isPressed ? Tone.glassPressed : .clear, in: Capsule())
                .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
        }
    }
}

extension AppStore.Tab {
    var title: String {
        switch self {
        case .home: "Home"
        case .sessions: "Sessions"
        case .inbox: "Inbox"
        case .settings: "Settings"
        }
    }

    var icon: IconName {
        switch self {
        case .home: .home
        case .sessions: .terminal
        case .inbox: .inbox
        case .settings: .settings
        }
    }
}
