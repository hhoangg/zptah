import Foundation
import Observation

/// A tinted theme, dark only. The colours are the web app's (`web/app/src/styles/tokens.css`), so a theme looks the
/// same on both.
public enum ColorTheme: String, CaseIterable, Sendable {
    case classic, cobalt, jade, copper, violet, blush

    var name: String { rawValue.capitalized }

    private var colors: [UInt32] {
        switch self {
        // background, sheet, surface, raised, bubble, rail, border, accent
        case .classic: [0x131313, 0x181818, 0x202020, 0x2A2A2A, 0x292929, 0x323232, 0x2F2F2F, 0x4C9EF5]
        case .cobalt: [0x0E1216, 0x12171C, 0x1B2025, 0x242A30, 0x22282F, 0x2B3036, 0x272D34, 0x5AA9F7]
        case .jade: [0x0E1612, 0x121C17, 0x1B2520, 0x24302A, 0x222F29, 0x2B3630, 0x27342E, 0x4CC38A]
        case .copper: [0x16110E, 0x1C1612, 0x251F1B, 0x302924, 0x2F2722, 0x362F2B, 0x342C27, 0xF0884A]
        case .violet: [0x110E16, 0x16121C, 0x1F1B25, 0x292430, 0x27222F, 0x2F2B36, 0x2C2734, 0x9D87F5]
        case .blush: [0x160E11, 0x1C1216, 0x251B1F, 0x302429, 0x2F2227, 0x362B2F, 0x34272C, 0xEC6FA3]
        }
    }

    var background: UInt32 { colors[0] }
    var sheet: UInt32 { colors[1] }
    var surface: UInt32 { colors[2] }
    var raised: UInt32 { colors[3] }
    var bubble: UInt32 { colors[4] }
    var rail: UInt32 { colors[5] }
    var border: UInt32 { colors[6] }
    var accent: UInt32 { colors[7] }
}

public enum AccentColor: String, CaseIterable, Sendable {
    case blue, teal, green, orange, red, pink, violet

    var hex: UInt32 {
        switch self {
        case .blue: 0x4C9EF5
        case .teal: 0x3CC4C4
        case .green: 0x4CC38A
        case .orange: 0xF0884A
        case .red: 0xF06A6A
        case .pink: 0xEC6FA3
        case .violet: 0x9D87F5
        }
    }
}

/// How this phone draws the app (S83): theme, accent and "Monos only". Nothing of it goes to a computer. Views that
/// read a colour of `Tone` are redrawn when it changes, because they read it from here.
@Observable
public final class Look: @unchecked Sendable {
    public static let shared = Look(defaults: .standard)

    public var theme: ColorTheme { didSet { defaults?.set(theme.rawValue, forKey: "zptah.theme") } }
    /// `nil` follows the theme.
    public var accent: AccentColor? { didSet { defaults?.set(accent?.rawValue, forKey: "zptah.accent") } }
    public var monosOnly: Bool { didSet { defaults?.set(monosOnly, forKey: "zptah.monosOnly") } }

    @ObservationIgnored private let defaults: UserDefaults?

    /// `nil` keeps nothing (tests).
    public init(defaults: UserDefaults?) {
        self.defaults = defaults
        theme = defaults?.string(forKey: "zptah.theme").flatMap(ColorTheme.init) ?? .classic
        accent = defaults?.string(forKey: "zptah.accent").flatMap(AccentColor.init)
        monosOnly = defaults?.bool(forKey: "zptah.monosOnly") ?? false
    }

    var accentHex: UInt32 { accent?.hex ?? theme.accent }
    /// The accent circle that is ringed: the theme's own colour when none was picked.
    var shownAccent: AccentColor? { AccentColor.allCases.first { $0.hex == accentHex } }
    var summary: String { "\(theme.name), dark" }
}
