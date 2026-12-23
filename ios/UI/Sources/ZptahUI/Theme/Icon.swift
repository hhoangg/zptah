import SwiftUI

/// One icon of the design. Takes the foreground colour; hidden from VoiceOver, because the control around it is labelled.
public struct Icon: View {
    let name: IconName
    @ScaledMetric private var size: CGFloat

    public init(_ name: IconName, size: CGFloat = 22) {
        self.name = name
        _size = ScaledMetric(wrappedValue: size, relativeTo: .body)
    }

    public var body: some View {
        Image(name.rawValue, bundle: .module)
            .renderingMode(.template)
            .resizable()
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// Something is running. Turns in eight steps, and stands still with Reduce Motion.
struct Spinner: View {
    var size: CGFloat = 18
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        if reduceMotion {
            Icon(.spinner, size: size)
        } else {
            TimelineView(.periodic(from: .distantPast, by: 0.12)) { context in
                let step = Int(context.date.timeIntervalSinceReferenceDate / 0.12) % 8
                Icon(.spinner, size: size).rotationEffect(.degrees(Double(step) * 45))
            }
        }
    }
}
