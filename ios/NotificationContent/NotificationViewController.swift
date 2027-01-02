import SwiftUI
import UIKit
import UserNotifications
import UserNotificationsUI
import ZptahShared
import ZptahUI

/// The held notification (S235 to S242, S248, S249). It only draws: it has no link to a computer, no key and no
/// session. A button is handed to the app, which checks it again and sends the answer.
final class NotificationViewController: UIViewController, UNNotificationContentExtension {
    private var hosted: UIHostingController<HeldNotification>?

    func didReceive(_ notification: UNNotification) {
        let shared = SharedState()
        let payload = NotificationPayload.parse(notification.request.content.userInfo)
        let signedIn = shared.signedIn
        let canControl = payload.map { shared.canControl($0.desktopId) } ?? false
        let view = HeldNotification(payload: payload, signedIn: signedIn, canControl: canControl)
        if let hosted {
            hosted.rootView = view
        } else {
            let host = UIHostingController(rootView: view)
            host.overrideUserInterfaceStyle = .dark
            host.sizingOptions = .preferredContentSize
            addChild(host)
            self.view.addSubview(host.view)
            host.view.translatesAutoresizingMaskIntoConstraints = false
            NSLayoutConstraint.activate([
                host.view.leadingAnchor.constraint(equalTo: self.view.leadingAnchor),
                host.view.trailingAnchor.constraint(equalTo: self.view.trailingAnchor),
                host.view.topAnchor.constraint(equalTo: self.view.topAnchor),
                host.view.bottomAnchor.constraint(equalTo: self.view.bottomAnchor),
            ])
            host.didMove(toParent: self)
            hosted = host
        }
        fit()
        extensionContext?.notificationActions = payload.map { NotificationRules.buttons($0, signedIn: signedIn, canControl: canControl).map(\.action) } ?? []
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        fit()
    }

    private func fit() {
        guard let hosted, view.bounds.width > 0 else { return }
        let height = hosted.sizeThatFits(in: CGSize(width: view.bounds.width, height: .greatestFiniteMagnitude)).height
        if abs(preferredContentSize.height - height) > 0.5 { preferredContentSize = CGSize(width: view.bounds.width, height: height) }
    }

    func didReceive(_ response: UNNotificationResponse, completionHandler completion: @escaping (UNNotificationContentExtensionResponseOption) -> Void) {
        completion(.dismissAndForwardAction)
    }
}
