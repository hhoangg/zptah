// Puts simulator screenshots next to their design exports.
//   swift compare-screens.swift <out folder> <screenshot> <design> [<screenshot> <design> ...]
// Writes <screenshot name>-vs-figma.png for each pair, and overview.png with all of them, six screens to a row.
import AppKit

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments.count >= 3, arguments.count % 2 == 1 else { fatalError("usage: <out> <screenshot> <design> ...") }
let out = URL(fileURLWithPath: arguments[0])
let height: CGFloat = 1704 // the design's 852, twice
let gap: CGFloat = 48
let caption: CGFloat = 72

func load(_ path: String) -> NSImage {
    guard let image = NSImage(contentsOfFile: path), let pixels = image.representations.first else { fatalError("cannot read \(path)") }
    image.size = NSSize(width: pixels.pixelsWide, height: pixels.pixelsHigh)
    return image
}

struct Column { let image: NSImage; let label: String; var width: CGFloat { image.size.width * height / image.size.height } }

func write(_ columns: [Column], to name: String) {
    let width = columns.reduce(gap) { $0 + $1.width + gap }
    let size = NSSize(width: width, height: height + caption + gap)
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width), pixelsHigh: Int(size.height), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    NSGraphicsContext.current?.imageInterpolation = .high
    NSColor(white: 0.28, alpha: 1).setFill()
    NSRect(origin: .zero, size: size).fill()
    var x = gap
    for column in columns {
        column.image.draw(in: NSRect(x: x, y: gap, width: column.width, height: height))
        NSAttributedString(string: column.label, attributes: [.font: NSFont.systemFont(ofSize: 30, weight: .medium), .foregroundColor: NSColor.white]).draw(at: NSPoint(x: x, y: height + gap + 16))
        x += column.width + gap
    }
    NSGraphicsContext.restoreGraphicsState()
    try! bitmap.representation(using: .png, properties: [:])!.write(to: out.appendingPathComponent(name))
}

var all: [Column] = []
for index in stride(from: 1, to: arguments.count, by: 2) {
    let shot = URL(fileURLWithPath: arguments[index]), design = URL(fileURLWithPath: arguments[index + 1])
    let name = shot.deletingPathExtension().lastPathComponent
    let pair = [
        Column(image: load(shot.path), label: "App: \(name)"),
        Column(image: load(design.path), label: "Figma: \(design.deletingPathExtension().lastPathComponent)"),
    ]
    write(pair, to: "\(name)-vs-figma.png")
    all += pair
}
// A grid at half size: app and design side by side, three pairs to a row.
let perRow = 6
let cell = NSSize(width: 395, height: 852)
let rows = (all.count + perRow - 1) / perRow
let size = NSSize(width: CGFloat(perRow) * (cell.width + gap / 2) + gap / 2, height: CGFloat(rows) * (cell.height + caption / 2 + gap / 2) + gap / 2)
let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size.width), pixelsHigh: Int(size.height), bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
NSGraphicsContext.current?.imageInterpolation = .high
NSColor(white: 0.28, alpha: 1).setFill()
NSRect(origin: .zero, size: size).fill()
for (index, column) in all.enumerated() {
    let x = gap / 2 + CGFloat(index % perRow) * (cell.width + gap / 2)
    let y = size.height - CGFloat(index / perRow + 1) * (cell.height + caption / 2 + gap / 2)
    let width = column.image.size.width * cell.height / column.image.size.height
    column.image.draw(in: NSRect(x: x, y: y, width: width, height: cell.height))
    NSAttributedString(string: column.label, attributes: [.font: NSFont.systemFont(ofSize: 20, weight: .medium), .foregroundColor: NSColor.white]).draw(at: NSPoint(x: x, y: y + cell.height + 6))
}
NSGraphicsContext.restoreGraphicsState()
try! bitmap.representation(using: .png, properties: [:])!.write(to: out.appendingPathComponent("overview.png"))
