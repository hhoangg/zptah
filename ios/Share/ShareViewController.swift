import UIKit

/// The share extension's screen (5.3).
final class ShareViewController: UIViewController {
    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
    }
}
