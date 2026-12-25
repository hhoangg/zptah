import SwiftUI

/// The colours of the design (Figma collection `zptah/color`, dark mode). The app is dark only; the surfaces and the
/// accent follow the theme picked in Appearance (`Look`).
public enum Tone {
    public static var background: Color { Color(hex: Look.shared.theme.background) }
    public static var sheet: Color { Color(hex: Look.shared.theme.sheet) }
    public static var surface: Color { Color(hex: Look.shared.theme.surface) }
    public static var raised: Color { Color(hex: Look.shared.theme.raised) }
    public static var bubble: Color { Color(hex: Look.shared.theme.bubble) }
    public static var rail: Color { Color(hex: Look.shared.theme.rail) }
    public static var border: Color { Color(hex: Look.shared.theme.border) }

    public static let text = Color(hex: 0xEBEBEB)
    public static let soft = Color(hex: 0xB4B4B4)
    public static let muted = Color(hex: 0x919191)
    public static let faint = Color(hex: 0x5C5C5C)

    public static var accent: Color { Color(hex: Look.shared.accentHex) }
    public static let success = Color(hex: 0x6EE7B7)
    public static let warning = Color(hex: 0xFBBF24)
    public static let danger = Color(hex: 0xF87171)
    public static let badge = Color(hex: 0xD92D20)
    public static let onBadge = Color.white

    public static var accentFill: Color { accent.opacity(0.16) }
    public static let successFill = success.opacity(0.14)
    public static let warningFill = warning.opacity(0.14)
    public static let dangerFill = danger.opacity(0.14)

    /// Primary buttons: dark text on a light fill.
    public static let inverse = Color(hex: 0x0C0C0C)
    public static let inverseSurface = Color(hex: 0xF2F2F2)
    public static let scrim = Color.black.opacity(0.6)

    // Floating glass.
    static let glass = Color(hex: 0x111111).opacity(0.62)
    static let glassEdge = Color.white.opacity(0.16)
    static let glassHighlight = Color.white.opacity(0.10)
    static let glassSelected = Color.black.opacity(0.5)
    static let glassPressed = Color.white.opacity(0.12)
    static let glassSolid = Color(hex: 0x262626)
}

/// Sizes that more than one component uses.
public enum Metric {
    /// Side margin of every screen.
    public static let margin: CGFloat = 16
    /// Where row text starts, and the divider under it.
    public static let rowInset: CGFloat = 52
    public static let cardRadius: CGFloat = 22
    public static let groupRadius: CGFloat = 20
    public static let bannerRadius: CGFloat = 18
    public static let wellRadius: CGFloat = 12
    public static let sheetRadius: CGFloat = 28
    /// The smallest touch target.
    public static let touch: CGFloat = 44

    /// Tab bar capsule: its height, and the gap under it down to the screen edge.
    static let tabBarHeight: CGFloat = 62
    static let tabBarBottom: CGFloat = 26
    /// Bottom inset of a tab screen, so the last row stops 16 above the capsule.
    static let tabBarInset: CGFloat = 104
    static let headerHeight: CGFloat = 56
}

public extension Color {
    init(hex: UInt32) {
        self.init(.sRGB, red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }

    /// `#rrggbb`, as the computer sends the colour of a Mono. Anything else is `nil`.
    init?(hexString: String) {
        guard hexString.count == 7, hexString.first == "#", let value = UInt32(hexString.dropFirst(), radix: 16) else { return nil }
        self.init(hex: value)
    }
}
