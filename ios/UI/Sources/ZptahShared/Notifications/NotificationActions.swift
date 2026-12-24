import UserNotifications
import ZptahUI

/// `NotificationRules` as iOS takes them: the categories the app registers, and the buttons of a held notification.
extension NotificationButton {
    public var action: UNNotificationAction {
        var options: UNNotificationActionOptions = needsUnlock ? .authenticationRequired : .foreground
        if style == .destructive { options.insert(.destructive) }
        let icon = UNNotificationActionIcon(systemImageName: symbol)
        if case .textInput(let placeholder) = style {
            return UNTextInputNotificationAction(identifier: id, title: title, options: options, icon: icon, textInputButtonTitle: "Send", textInputPlaceholder: placeholder)
        }
        return UNNotificationAction(identifier: id, title: title, options: options, icon: icon)
    }
}

extension NotificationRules {
    public static var categories: Set<UNNotificationCategory> {
        Set(NotificationCategory.allCases.map { category in
            UNNotificationCategory(identifier: category.rawValue, actions: buttons(category).map(\.action), intentIdentifiers: [],
                                   hiddenPreviewsBodyPlaceholder: category.placeholder, categorySummaryFormat: "%u more notifications", options: [])
        })
    }
}
