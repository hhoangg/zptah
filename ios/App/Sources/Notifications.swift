import CoreLocation
import Foundation
import UserNotifications

/// Local notifications posted by the app while it runs (no APNs: a free Apple ID has no Push capability).
///
/// The categories, action ids and `userInfo` keys are the contract a later APNs sender (Worker) and Notification
/// Service Extension would reuse: a remote payload with `aps.category` = one of `Category` and the same `userInfo`
/// lands in the same action handler below. Adding APNs needs registration, the Worker sender and the extension,
/// not a new UI path.
enum NotificationContract {
    enum Category: String { case approval = "APPROVAL", question = "QUESTION", finished = "FINISHED" }
    enum Action: String { case allow = "ALLOW_ONCE", deny = "DENY", reply = "REPLY" }
    /// `userInfo` keys: `target` (session|mono), `id`, `conversationId`, optional `requestId` (approval: string,
    /// question: number), optional `desktopId`.
    static let target = "target", id = "id", conversationId = "conversationId", requestId = "requestId", desktopId = "desktopId"
}

final class NotificationCenterBridge: NSObject, UNUserNotificationCenterDelegate {
    weak var model: AppModel?

    override init() {
        super.init()
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        let allow = UNNotificationAction(identifier: NotificationContract.Action.allow.rawValue, title: "Allow once", options: [.authenticationRequired])
        let deny = UNNotificationAction(identifier: NotificationContract.Action.deny.rawValue, title: "Deny", options: [.destructive, .authenticationRequired])
        let reply = UNTextInputNotificationAction(identifier: NotificationContract.Action.reply.rawValue, title: "Answer", options: [.authenticationRequired], textInputButtonTitle: "Send", textInputPlaceholder: "Your answer")
        center.setNotificationCategories([
            UNNotificationCategory(identifier: NotificationContract.Category.approval.rawValue, actions: [allow, deny], intentIdentifiers: []),
            UNNotificationCategory(identifier: NotificationContract.Category.question.rawValue, actions: [reply], intentIdentifiers: []),
            UNNotificationCategory(identifier: NotificationContract.Category.finished.rawValue, actions: [], intentIdentifiers: []),
        ])
    }

    func requestPermission() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])) ?? false
    }

    /// Posts one alert. For an approval it reads the conversation first so Allow/Deny can answer the exact request.
    @MainActor
    func post(_ alert: Alert, model: AppModel) async {
        let content = UNMutableNotificationContent()
        let conversationId = alert.target == "mono" ? "mono:\(alert.id)" : alert.id
        var info: [String: Any] = [NotificationContract.target: alert.target, NotificationContract.id: alert.id, NotificationContract.conversationId: conversationId]
        if let desktop = model.currentDesktop { info[NotificationContract.desktopId] = desktop.id }
        content.title = alert.title
        content.sound = .default
        switch alert.kind {
        case .approval:
            content.categoryIdentifier = NotificationContract.Category.approval.rawValue
            if let read = try? await model.request("conversation.read", ["conversationId": conversationId]),
               let first = (read["approvals"] as? [[String: Any]])?.first, let requestId = first["requestId"] as? String {
                info[NotificationContract.requestId] = requestId
                content.body = "\(first["label"] as? String ?? "Approval"): \(first["detail"] as? String ?? "")"
            } else {
                content.body = "Waiting for your approval"
            }
            if !model.canControl { content.categoryIdentifier = NotificationContract.Category.finished.rawValue }
        case .question:
            content.categoryIdentifier = NotificationContract.Category.question.rawValue
            content.body = "Has a question for you"
            if let read = try? await model.request("conversation.read", ["conversationId": conversationId]),
               let q = read["question"] as? [String: Any], let requestId = q["requestId"] as? Int {
                info[NotificationContract.requestId] = requestId
                if let first = (q["questions"] as? [[String: Any]])?.first, let prompt = first["prompt"] as? String { content.body = prompt }
            }
            if !model.canControl { content.categoryIdentifier = NotificationContract.Category.finished.rawValue }
        case .finished:
            content.categoryIdentifier = NotificationContract.Category.finished.rawValue
            content.body = "Finished"
        }
        content.userInfo = info
        let request = UNNotificationRequest(identifier: "\(alert.target)-\(alert.id)-\(content.categoryIdentifier)", content: content, trigger: nil)
        try? await UNUserNotificationCenter.current().add(request)
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .sound]
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let info = response.notification.request.content.userInfo
        guard let target = info[NotificationContract.target] as? String, let id = info[NotificationContract.id] as? String,
              let conversationId = info[NotificationContract.conversationId] as? String else { return }
        await MainActor.run {
            guard let model = self.model else { return }
            Task { @MainActor in
                switch response.actionIdentifier {
                case NotificationContract.Action.allow.rawValue, NotificationContract.Action.deny.rawValue:
                    guard let requestId = info[NotificationContract.requestId] as? String else { return model.handle(url: Self.url(target, id)) }
                    let allow = response.actionIdentifier == NotificationContract.Action.allow.rawValue
                    do { try await model.answerApproval(conversationId: conversationId, requestId: requestId, allow: allow) } catch { model.handle(url: Self.url(target, id)) }
                case NotificationContract.Action.reply.rawValue:
                    let text = (response as? UNTextInputNotificationResponse)?.userText ?? ""
                    guard let requestId = info[NotificationContract.requestId] as? Int, !text.isEmpty else { return model.handle(url: Self.url(target, id)) }
                    // A typed reply answers the first question as its custom answer (when allowed; else open the app).
                    do {
                        let read = try await model.request("conversation.read", ["conversationId": conversationId])
                        guard let q = read["question"] as? [String: Any], (q["requestId"] as? Int) == requestId,
                              let first = (q["questions"] as? [[String: Any]])?.first, let qid = first["id"] as? String,
                              first["allowCustom"] as? Bool == true else { return model.handle(url: Self.url(target, id)) }
                        try await model.answerQuestion(conversationId: conversationId, requestId: requestId, reply: ["kind": "answered", "answers": [qid: [String]()], "custom": [qid: text]])
                    } catch { model.handle(url: Self.url(target, id)) }
                default:
                    model.handle(url: Self.url(target, id))
                }
            }
        }
    }

    static func url(_ target: String, _ id: String) -> URL {
        URL(string: "zptah://\(target)/\(id.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? id)")!
    }
}

/// Opt-in, off by default: low-accuracy continuous location in the background, used ONLY so iOS keeps the app
/// (and its relay connection) running. Locations are dropped as they arrive: never stored, never sent.
final class KeepAlive: NSObject, CLLocationManagerDelegate {
    private let manager = CLLocationManager()
    var onChange: ((Bool) -> Void)?
    private(set) var running = false

    override init() {
        super.init()
        manager.delegate = self
        manager.desiredAccuracy = kCLLocationAccuracyThreeKilometers
        manager.distanceFilter = CLLocationDistanceMax
        manager.pausesLocationUpdatesAutomatically = false
        manager.activityType = .other
    }

    func start() {
        switch manager.authorizationStatus {
        case .notDetermined: manager.requestAlwaysAuthorization()
        case .authorizedAlways, .authorizedWhenInUse: begin()
        default: break
        }
    }

    func stop() {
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
