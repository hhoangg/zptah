import SwiftUI
import UIKit

/// The text styles of the design (Figma `App/*`), drawn with the system font: the design uses Inter and Roboto Mono
/// only because Figma cannot use San Francisco. Every style scales with Dynamic Type.
public struct TypeStyle: Equatable, Sendable {
    let size: CGFloat
    let lineHeight: CGFloat
    let weight: Weight
    let relativeTo: Font.TextStyle
    var monospaced = false

    enum Weight: Sendable { case regular, medium, semibold, bold }

    public static let display = TypeStyle(size: 32, lineHeight: 38, weight: .bold, relativeTo: .largeTitle)
    public static let title = TypeStyle(size: 22, lineHeight: 28, weight: .semibold, relativeTo: .title2)
    public static let headline = TypeStyle(size: 17, lineHeight: 22, weight: .semibold, relativeTo: .headline)
    public static let row = TypeStyle(size: 16, lineHeight: 21, weight: .medium, relativeTo: .body)
    public static let body = TypeStyle(size: 16, lineHeight: 23, weight: .regular, relativeTo: .body)
    public static let button = TypeStyle(size: 16, lineHeight: 20, weight: .semibold, relativeTo: .body)
    public static let label = TypeStyle(size: 15, lineHeight: 20, weight: .medium, relativeTo: .subheadline)
    public static let labelRegular = TypeStyle(size: 15, lineHeight: 20, weight: .regular, relativeTo: .subheadline)
    public static let meta = TypeStyle(size: 13, lineHeight: 18, weight: .regular, relativeTo: .footnote)
    public static let metaMedium = TypeStyle(size: 13, lineHeight: 18, weight: .medium, relativeTo: .footnote)
    public static let caption = TypeStyle(size: 12, lineHeight: 16, weight: .medium, relativeTo: .caption)
    public static let micro = TypeStyle(size: 11, lineHeight: 14, weight: .medium, relativeTo: .caption2)
    public static let code = TypeStyle(size: 13, lineHeight: 19, weight: .regular, relativeTo: .footnote, monospaced: true)

    /// `App/codes`: diff lines and the figures beside a step.
    public static let codeSmall = TypeStyle(size: 12, lineHeight: 17, weight: .regular, relativeTo: .caption, monospaced: true)
    /// The large figure of a visual and of the context sheet.
    public static let number = TypeStyle(size: 28, lineHeight: 34, weight: .semibold, relativeTo: .title)

    var fontWeight: Font.Weight {
        switch weight {
        case .regular: .regular
        case .medium: .medium
        case .semibold: .semibold
        case .bold: .bold
        }
    }

    /// The font's own line height at `size`, to work out how much the design adds.
    func naturalLineHeight(at size: CGFloat) -> CGFloat {
        (monospaced ? UIFont.monospacedSystemFont(ofSize: size, weight: .regular) : UIFont.systemFont(ofSize: size)).lineHeight
    }
}

private struct TypeStyleModifier: ViewModifier {
    let style: TypeStyle
    @ScaledMetric private var scale: CGFloat

    init(style: TypeStyle) {
        self.style = style
        _scale = ScaledMetric(wrappedValue: 1, relativeTo: style.relativeTo)
    }

    func body(content: Content) -> some View {
        let size = style.size * scale
        let extra = max(0, style.lineHeight * scale - style.naturalLineHeight(at: size))
        content
            .font(.system(size: size, weight: style.fontWeight, design: style.monospaced ? .monospaced : .default))
            .lineSpacing(extra)
            .padding(.vertical, extra / 2)
    }
}

public extension View {
    /// Font, line height and colour of a text style.
    func type(_ style: TypeStyle, _ color: Color = Tone.text) -> some View {
        modifier(TypeStyleModifier(style: style)).foregroundStyle(color)
    }

    /// Makes the touch area at least 44 high without moving anything around it. For the label of a button.
    func touchTarget(height: CGFloat) -> some View {
        let extra = max(0, (Metric.touch - height) / 2)
        return padding(.vertical, extra).contentShape(Rectangle()).padding(.vertical, -extra)
    }
}
