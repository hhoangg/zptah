import CoreLocation
import Foundation
import UIKit
import UserNotifications
import ZptahShared
import ZptahUI

/// What is on the lock screen and waiting to come, so tests can stand in for it.
protocol NotificationShelf {
    func add(_ request: UNNotificationRequest) async
    func removeDelivered(_ identifiers: [String])
    /// What is on the lock screen now, with the request each one names.
    func delivered() async -> [(identifier: String, requestId: String?)]
    func removeAll()
}

struct SystemShelf: NotificationShelf {
    func add(_ request: UNNotificationRequest) async { try? await UNUserNotificationCenter.current().add(request) }
    func removeDelivered(_ identifiers: [String]) { UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: identifiers) }
    func delivered() async -> [(identifier: String, requestId: String?)] {
        await UNUserNotificationCenter.current().deliveredNotifications().map {
            ($0.request.identifier, NotificationPayload.parse($0.request.content.userInfo)?.requestId)
        }
    }
    func removeAll() {
        UNUserNotificationCenter.current().removeAllDeliveredNotifications()
        UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
    }
}

/// The app's notifications: the categories, the local ones it posts while it runs (no APNs: a free Apple ID has no
/// Push capability), and what a tap or a button does. A push of a later sender uses the same `userInfo`
/// (`NotificationPayload`) and lands in the same place; the app does not register for push.
final class NotificationCenterBridge: NSObject, UNUserNotificationCenterDelegate {
    weak var model: AppModel?
    var shelf: any NotificationShelf = SystemShelf()
    /// How often each identifier was posted, to tell whether a notification is still the one it was.
    @MainActor private var posted: [String: Int] = [:]

    override init() {
        super.init()
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.setNotificationCategories(NotificationRules.categories)
    }

    /// What was shown for an account that is gone.
    func removeAll() { shelf.removeAll() }

    /// One per chat and purpose, so a new one replaces the older one of the same chat (S223).
    static func identifier(_ desktopId: String, _ conversationId: String, asks: Bool) -> String {
        "\(desktopId):\(conversationId):\(asks ? "ask" : "done")"
    }

    func requestPermission() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])) ?? false
    }

    /// Posts one alert. For a request it reads the conversation first, so the notification says exactly what a button
    /// would answer. Reading waits, so `stillOpen` is asked before it is posted: the computer may have been left.
    @MainActor
    func post(_ alert: Alert, model: AppModel, stillOpen: () -> Bool) async {
        guard let desktop = model.currentDesktop else { return }
        let payload = await model.payload(for: alert, desktop: desktop)
        let asks = alert.kind != .finished
        let answers = model.canControl && (payload.kind != .approval && payload.kind != .browser || model.remoteApprovals)
        guard stillOpen() else { return }
        await add(payload, canControl: answers, identifier: Self.identifier(desktop.id, payload.conversationId, asks: asks))
    }

    @MainActor
    func add(_ payload: NotificationPayload, canControl: Bool, identifier: String) async {
        let content = UNMutableNotificationContent()
        let words = NotificationText.alert(payload)
        content.title = words.title
        content.body = words.body
        content.sound = payload.result == nil ? .default : nil
        content.categoryIdentifier = NotificationRules.category(payload, canControl: canControl).rawValue
        // Two stacks per computer: what waits for the user, and what is over (S243).
        content.threadIdentifier = "\(payload.desktopId).\(payload.kind == .finished || payload.kind == .failed ? "done" : "needs")"
        content.userInfo = payload.userInfo
        posted[identifier, default: 0] += 1
        if payload.result == nil, payload.kind != .finished { model?.announced[identifier] = payload.requestId }
        await shelf.add(UNNotificationRequest(identifier: identifier, content: content, trigger: nil))
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .sound, .list]
    }

    /// iOS keeps the app running until this returns, so the answer is sent before it does. On the main actor, because
    /// UIKit ends the app when the call finishes anywhere else.
    @MainActor
    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        await handle(
            action: response.actionIdentifier, typed: (response as? UNTextInputNotificationResponse)?.userText,
            userInfo: response.notification.request.content.userInfo, identifier: response.notification.request.identifier
        )
    }

    @MainActor
    func handle(action: String, typed: String?, userInfo: [AnyHashable: Any], identifier: String) async {
        guard let model, action != UNNotificationDismissActionIdentifier else { return }
        let payload = NotificationPayload.parse(userInfo)
        guard action != UNNotificationDefaultActionIdentifier, action != NotificationButton.open, let payload else {
            return await model.openNotification(payload)
        }
        let task = UIApplication.shared.beginBackgroundTask()
        defer { UIApplication.shared.endBackgroundTask(task) }
        let turn = model.accountTurn
        let before = posted[identifier]
        guard let result = await model.performAction(action, payload, typed: typed), turn == model.accountTurn else { return }
        var replaced = payload
        replaced.result = result
        // The next request of the chat may have been posted meanwhile, under the same identifier: it stays.
        let target = posted[identifier] == before ? identifier : identifier + ":result"
        shelf.removeDelivered([target])
        await add(replaced, canControl: true, identifier: target)
        let mine = posted[target]
        // Signed out while it was posted.
        guard turn == model.accountTurn else { return shelf.removeDelivered([target]) }
        guard result.state.isDone else { return }
        try? await Task.sleep(for: model.resultLifetime)
        guard posted[target] == mine else { return }
        shelf.removeDelivered([target])
    }
}

/// Opt-in, off by default: low-accuracy continuous location in the background, used ONLY so iOS keeps the app
/// (and its relay connection) running. Locations are dropped as they arrive: never stored, never sent.
final class KeepAlive: NSObject, CLLocationManagerDelegate {
    private let manager = CLLocationManager()
    var onChange: ((Bool) -> Void)?
    private(set) var running = false
    /// Asked to run; whether it does also depends on what iOS allows.
    private(set) var wanted = false

    override init() {
        super.init()
        manager.delegate = self
        manager.desiredAccuracy = kCLLocationAccuracyThreeKilometers
        manager.distanceFilter = CLLocationDistanceMax
        manager.pausesLocationUpdatesAutomatically = false
        manager.activityType = .other
    }

    func start() {
        wanted = true
        switch manager.authorizationStatus {
        case .notDetermined: manager.requestAlwaysAuthorization()
        case .authorizedAlways, .authorizedWhenInUse: begin()
        default: break
        }
    }

    func stop() {
        wanted = false
        manager.stopUpdatingLocation()
        manager.allowsBackgroundLocationUpdates = false
        running = false
    }

    private func begin() {
        manager.allowsBackgroundLocationUpdates = true
        manager.showsBackgroundLocationIndicator = true
        manager.startUpdatingLocation()
        running = true
    }

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        if UserDefaults.standard.bool(forKey: "keepAlive"), manager.authorizationStatus == .authorizedAlways || manager.authorizationStatus == .authorizedWhenInUse { begin() }
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        // Deliberately ignored: the location is not read, stored or sent.
        onChange?(true)
    }

    func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {}
}
