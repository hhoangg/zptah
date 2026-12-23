import SwiftUI

/// The one floating material of the design ("Floating glass" on the Components page): the tab bar, the message box and
/// the header buttons. Never on cards, rows, banners, toasts or sheets.
///
/// It is drawn from a system blur and the design's own tint, edge and shadow, so it looks the same on every iOS
/// version. With Reduce Transparency every glass control turns solid.
struct GlassBackground<S: InsettableShape>: View {
    enum Elevation {
        case bar, button
        var radius: CGFloat { self == .bar ? 12 : 4 }
        var y: CGFloat { self == .bar ? 8 : 2 }
        var opacity: Double { self == .bar ? 0.45 : 0.35 }
    }

    let shape: S
    let elevation: Elevation
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.solidGlass) private var solidGlass

    var body: some View {
        ZStack {
            // The shadow falls around the glass only: under it, it would darken what shows through.
            shape.fill(.black)
                .shadow(color: .black.opacity(elevation.opacity), radius: elevation.radius, y: elevation.y)
                .mask(Outside(shape: shape).fill(style: FillStyle(eoFill: true)))
            if reduceTransparency || solidGlass {
                shape.fill(Tone.glassSolid)
            } else {
                shape.fill(.ultraThinMaterial)
                shape.fill(Tone.glass)
            }
            shape.inset(by: 1).strokeBorder(
                LinearGradient(colors: [Tone.glassHighlight, .clear], startPoint: .top, endPoint: UnitPoint(x: 0.5, y: 0.35)),
                lineWidth: 1
            )
            shape.strokeBorder(Tone.glassEdge, lineWidth: 1)
        }
        .accessibilityHidden(true)
    }

    private struct Outside: Shape {
        let shape: S
        func path(in rect: CGRect) -> Path {
            var path = Path(rect.insetBy(dx: -60, dy: -60))
            path.addPath(shape.path(in: rect))
            return path
        }
    }
}

extension View {
    func glass<S: InsettableShape>(_ shape: S, elevation: GlassBackground<S>.Elevation) -> some View {
        background { GlassBackground(shape: shape, elevation: elevation) }
    }
}

private struct SolidGlassKey: EnvironmentKey { static let defaultValue = false }

public extension EnvironmentValues {
    /// Shows the Reduce Transparency look without the system setting (previews and screenshots).
    var solidGlass: Bool {
        get { self[SolidGlassKey.self] }
        set { self[SolidGlassKey.self] = newValue }
    }
}

/// The background fading in behind a floating bar, so rows disappear below it. No line and no solid strip.
struct BottomFade: View {
    /// How far the fade starts above the glass.
    static let lead: CGFloat = 16
    /// Height from the top of the glass down to the screen edge.
    let height: CGFloat

    var body: some View {
        LinearGradient(
            stops: [
                .init(color: Tone.background.opacity(0), location: 0),
                .init(color: Tone.background.opacity(0.12), location: 0.2),
                .init(color: Tone.background.opacity(0.5), location: 0.42),
                .init(color: Tone.background.opacity(0.88), location: 0.6),
                .init(color: Tone.background, location: 0.72),
            ],
            startPoint: .top, endPoint: .bottom
        )
        .frame(height: height + Self.lead)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Rows fade out under the header, so a title never sits on a row.
struct HeaderFade: View {
    /// How far the fade runs on below the header.
    var tail: CGFloat = 12

    var body: some View {
        LinearGradient(
            stops: [
                .init(color: Tone.background, location: 0),
                .init(color: Tone.background.opacity(0.98), location: 0.6),
                .init(color: Tone.background.opacity(0.95), location: 0.85),
                .init(color: Tone.background.opacity(0), location: 1),
            ],
            startPoint: .top, endPoint: .bottom
        )
        .padding(.bottom, -tail)
        .ignoresSafeArea(edges: .top)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}
