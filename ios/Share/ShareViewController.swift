import SwiftUI
import UIKit
import ZptahShared
import ZptahUI

/// The share extension (5.3): the sheet of the design over whatever was shared from.
final class ShareViewController: UIViewController {
    private var model: ShareModel?

    override func viewDidLoad() {
        super.viewDidLoad()
        let model = ShareModel(backend: LinkShareBackend(), ledger: FileShareLedger())
        self.model = model
        let actions = ShareActions(
            close: { [weak self] in self?.extensionContext?.completeRequest(returningItems: nil) },
            openApp: { [weak self] url in self?.open(url) }
        )
        let host = UIHostingController(rootView: ShareSheetView(model: model, actions: actions, embedded: true))
        // The card iOS presents the extension in is light on a light phone, and the design is dark only.
        overrideUserInterfaceStyle = .dark
        host.view.backgroundColor = .clear
        view.backgroundColor = UIColor(Tone.sheet)
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
        // Swiping the sheet away is not a way to stop a send that is on its way.
        isModalInPresentation = true

        let items = extensionContext?.inputItems as? [NSExtensionItem] ?? []
        Task {
            await model.start { await ShareIntake.read(items, scratch: $0) }
        }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        model?.cancel()
    }

    /// An extension has no public call that opens its app; the application object on the responder chain does it.
    private func open(_ url: URL) {
        var responder: UIResponder? = self
        while let next = responder {
            if let application = next as? UIApplication {
                application.open(url, options: [:], completionHandler: nil)
                break
            }
            responder = next.next
        }
        extensionContext?.completeRequest(returningItems: nil)
    }
}
