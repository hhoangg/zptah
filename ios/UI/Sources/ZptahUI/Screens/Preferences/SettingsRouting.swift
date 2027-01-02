import Foundation

extension AppStore {
    /// Where a settings row leads: its page once it is built, otherwise the note that it comes later.
    func settingsRoute(_ title: String) -> Route {
        if title == SettingsPage.vault.title, vaultBackend != nil { return .vault(.list) }
        if title == SettingsPage.cloud.title, cloudBackend?.offersCloud == true { return .cloud(.instances) }
        if title == SettingsPage.appearance.title { return .preferences(.appearance) }
        if computerSettingsBackend != nil {
            switch title {
            case "Computer settings": return .computerSettings(.overview)
            case SettingsPage.usage.title: return .computerSettings(.usage)
            case SettingsPage.devices.title: return .computerSettings(.devices)
            case SettingsPage.bug.title: return .computerSettings(.bugReport)
            default: break
            }
        }
        guard preferencesBackend != nil else { return .upcoming(title) }
        return switch title {
        case SettingsPage.notifications.title: .preferences(.notifications)
        case SettingsPage.profile.title: .preferences(.profile)
        case SettingsPage.connected.title: .preferences(.connected)
        case SettingsPage.invites.title: .preferences(.invites)
        default: .upcoming(title)
        }
    }
}
