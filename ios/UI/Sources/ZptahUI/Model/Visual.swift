import Foundation

/// The component tree of a visual, as the computer renders it (crates/monocode-core/src/visual/model.rs). Colours are
/// theme names, text is plain text.
public indirect enum VisualNode: Hashable, Sendable {
    public enum Direction: Hashable, Sendable { case column, row, card, grid(columns: Int) }

    public struct Series: Hashable, Sendable {
        public var label: String
        public var values: [Double]
        public var color: String?

        public init(label: String, values: [Double], color: String? = nil) {
            self.label = label
            self.values = values
            self.color = color
        }
    }

    public struct Slice: Hashable, Sendable {
        public var label: String
        public var value: Double
        public var color: String?

        public init(label: String, value: Double, color: String? = nil) {
            self.label = label
            self.value = value
            self.color = color
        }
    }

    case group(Direction, [VisualNode])
    case text(String, size: String, color: String)
    case stat(label: String, value: String, detail: String?, delta: String?, color: String)
    case table(columns: [String], rows: [[String]])
    case chart(type: String, series: [Series], labels: [String], height: Double)
    case gauge(label: String, value: Double, min: Double, max: Double, unit: String?)
    case donut(slices: [Slice], label: String?, value: String?)
    case progress(label: String, value: Double, max: Double, detail: String?)
    case button(label: String, handler: String, disabled: Bool)
    case toggle(label: String, value: Bool, handler: String)
    case input(label: String, value: String, placeholder: String?, handler: String)
    case select(label: String, options: [String], selected: Int, handler: String)
    /// `prefix` is what stands before the number ("$"); the computer sends none today.
    case slider(label: String, value: Double, min: Double, max: Double, step: Double, handler: String, prefix: String)
    case tabs(labels: [String], selected: Int, handler: String)
    case flow(FlowGraph, title: String?)
    /// A part this phone cannot draw, by its kind.
    case unsupported(String)
}
