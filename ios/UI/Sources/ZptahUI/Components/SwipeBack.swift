import SwiftUI
import UIKit

extension View {
    /// Keeps the swipe from the left edge on a page whose navigation bar is hidden (the design draws its own header).
    func swipeToGoBack(_ enabled: Bool = true) -> some View { background { SwipeBack(enabled: enabled).accessibilityHidden(true) } }
}

private struct SwipeBack: UIViewControllerRepresentable {
    /// False while leaving would lose something, so only the back button, which asks, leaves.
    var enabled = true

    func makeUIViewController(context: Context) -> Controller { Controller() }
    func updateUIViewController(_ controller: Controller, context: Context) { controller.enabled = enabled }

    final class Controller: UIViewController, UIGestureRecognizerDelegate {
        private weak var previous: UIGestureRecognizerDelegate?
        var enabled = true

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            guard let gesture = navigationController?.interactivePopGestureRecognizer, gesture.delegate !== self else { return }
            previous = gesture.delegate
            gesture.delegate = self
            gesture.isEnabled = true
        }

        override func viewWillDisappear(_ animated: Bool) {
            super.viewWillDisappear(animated)
            guard let gesture = navigationController?.interactivePopGestureRecognizer, gesture.delegate === self else { return }
            gesture.delegate = previous
        }

        func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
            enabled && (navigationController?.viewControllers.count ?? 0) > 1
        }
    }
}
