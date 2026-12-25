import SwiftUI

/// The ten pixel mascots, on an 8 by 8 grid. Same sprites as the web and the desktop app.
public enum Mascot: String, CaseIterable, Sendable {
    case invader, ghost, robot, cat, skull, crab, mushroom, rocket, dino, frog

    var rows: [String] {
        switch self {
        case .invader: ["..#..#..", ".######.", "##.##.##", "########", ".######.", ".#.##.#.", "#.#..#.#", "........"]
        case .ghost: ["..####..", ".######.", "##.##.##", "########", "########", "########", "########", "#.##.##."]
        case .robot: ["...#....", ".######.", ".#.##.#.", ".######.", ".#....#.", ".######.", "..#..#..", "........"]
        case .cat: [".#....#.", ".##..##.", "########", "#.####.#", "########", "###..###", ".######.", "..#..#.."]
        case .skull: [".######.", "########", "##.##.##", "########", ".##..##.", ".######.", ".#.##.#.", "........"]
        case .crab: ["#......#", ".#....#.", ".######.", "##.##.##", "########", "#.####.#", "#......#", "........"]
        case .mushroom: ["..####..", ".######.", "########", "##.##.##", "########", "...##...", "...##...", "..####.."]
        case .rocket: ["...##...", "..####..", "..#..#..", "..####..", ".######.", ".######.", "##....##", "..####.."]
        case .dino: ["...#####", "...##.##", "...#####", ".#######", "########", "#####...", ".##.##..", "..#..#.."]
        case .frog: ["........", "##....##", "#.####.#", "########", "########", ".######.", "##....##", "........"]
        }
    }
}

/// How a Mono looks: its mascot and its colour.
public struct MonoLook: Hashable, Sendable {
    public var mascot: Mascot
    public var color: Color

    public init(_ mascot: Mascot, _ color: Color) {
        self.mascot = mascot
        self.color = color
    }

    /// The nine colours the design offers.
    public static let blue = Color(hex: 0x459CF7)
    public static let red = Color(hex: 0xEA603E)
    public static let yellow = Color(hex: 0xF4BF25)
    public static let green = Color(hex: 0x39C363)
    public static let pink = Color(hex: 0xE45A9F)
    public static let purple = Color(hex: 0xB168D4)
    public static let teal = Color(hex: 0x37BEB4)
    public static let orange = Color(hex: 0xEF8C39)
    public static let violet = Color(hex: 0x8B63E9)
}

struct PixelMono: View {
    let look: MonoLook
    @ScaledMetric private var size: CGFloat

    init(_ look: MonoLook, size: CGFloat = 44) {
        self.look = look
        _size = ScaledMetric(wrappedValue: size, relativeTo: .body)
    }

    var body: some View {
        PixelGrid(rows: look.mascot.rows)
            .fill(look.color)
            .padding(size / 11)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// A mascot as a shape, for the places that draw it at a size of their own.
public struct MascotShape: Shape {
    private let grid: PixelGrid
    public init(_ mascot: Mascot) { grid = PixelGrid(rows: mascot.rows) }
    public func path(in rect: CGRect) -> Path { grid.path(in: rect) }
}

private struct PixelGrid: Shape {
    let rows: [String]

    func path(in rect: CGRect) -> Path {
        let cell = rect.width / 8
        var path = Path()
        for (y, row) in rows.enumerated() {
            // One rectangle per run, so there are no seams between neighbours.
            var start: Int?
            for (x, character) in (row + ".").enumerated() {
                if character == "#" { start = start ?? x } else if let from = start {
                    path.addRect(CGRect(x: rect.minX + CGFloat(from) * cell, y: rect.minY + CGFloat(y) * cell, width: CGFloat(x - from) * cell, height: cell))
                    start = nil
                }
            }
        }
        return path
    }
}
