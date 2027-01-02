import SwiftUI
import UIKit

extension View {
    /// While the app is not in front, every window is covered, sheets included, so the app switcher's picture shows
    /// nothing. `on` is whether anything on screen needs it.
    func coversWhenInactive(_ on: @escaping () -> Bool) -> some View {
        onReceive(NotificationCenter.default.publisher(for: UIApplication.willResignActiveNotification)) { _ in
            if on() { PrivacyCover.show() }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in PrivacyCover.hide() }
    }
}

/// An opaque view on top of each window. It sits in the window rather than in SwiftUI, so it also covers what is
/// presented over the app, and it is in place before iOS takes its picture.
@MainActor
enum PrivacyCover {
    static let tag = 0x7A70

    static var windows: [UIWindow] {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
    }

    static func show(in windows: [UIWindow]? = nil) {
        for window in windows ?? self.windows where window.viewWithTag(tag) == nil {
            let cover = UIView(frame: window.bounds)
            cover.tag = tag
            cover.backgroundColor = UIColor(Tone.background)
            cover.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            window.addSubview(cover)
        }
    }

    static func hide(in windows: [UIWindow]? = nil) {
        for window in windows ?? self.windows { window.viewWithTag(tag)?.removeFromSuperview() }
    }
}
