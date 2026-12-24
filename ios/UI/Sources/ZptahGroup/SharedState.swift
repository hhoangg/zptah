import Foundation

/// What the app and its extensions share, in the app group. No secrets and no content: only whether someone is signed
/// in, which computers this phone may answer, and the privacy switch of the widgets and Live Activities.
/// `AppModel.clearAccount()` removes it.
public struct SharedState {
    private let defaults: UserDefaults

    public init(defaults: UserDefaults? = nil) {
        self.defaults = defaults ?? UserDefaults(suiteName: AppGroup.id) ?? .standard
    }

    private enum Key {
        static let signedIn = "shared.signedIn", control = "shared.control", hideWhileLocked = "shared.hideWhileLocked", showActivities = "shared.showActivities"
        /// Everything `clear()` removes. A part that keeps something else here adds its key.
        static let all = [signedIn, control]
    }

    /// False until the app says so: a phone that is signed out shows no content anywhere.
    public var signedIn: Bool {
        get { defaults.bool(forKey: Key.signedIn) }
        nonmutating set { defaults.set(newValue, forKey: Key.signedIn) }
    }

    public func canControl(_ desktopId: String) -> Bool { (defaults.stringArray(forKey: Key.control) ?? []).contains(desktopId) }

    public func setControl(_ control: Bool, _ desktopId: String) {
        var all = Set(defaults.stringArray(forKey: Key.control) ?? [])
        if control { all.insert(desktopId) } else { all.remove(desktopId) }
        defaults.set(all.sorted(), forKey: Key.control)
    }

    /// "Hide while locked" of widgets and Live Activities (S288): on until the user turns it off.
    public var hideWhileLocked: Bool {
        get { defaults.object(forKey: Key.hideWhileLocked) as? Bool ?? true }
        nonmutating set { defaults.set(newValue, forKey: Key.hideWhileLocked) }
    }

    /// Live Activities for turns started on this phone (S288): on until the user turns it off.
    public var showActivities: Bool {
        get { defaults.object(forKey: Key.showActivities) as? Bool ?? true }
        nonmutating set { defaults.set(newValue, forKey: Key.showActivities) }
    }

    public func clear() { for key in Key.all { defaults.removeObject(forKey: key) } }
}
