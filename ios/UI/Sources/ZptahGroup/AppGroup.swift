import Foundation

/// What the app and its extensions share. On a phone both groups need the paid Apple program; the simulator has
/// them without it.
public enum AppGroup {
    public static let id = "group.app.zptah.ios"

    /// The folder all of them can read and write; `nil` when the build is not signed for the group.
    public static var container: URL? { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: id) }

    /// The Keychain access group of the app and the share extension, with the team prefix the build put in.
    public static var keychainGroup: String? { Bundle.main.object(forInfoDictionaryKey: "ZptahKeychainGroup") as? String }
}
