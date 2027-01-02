import SwiftUI

/// A `FlowGraph` in rows (or columns), with right-angled connectors and their words.
struct FlowchartView: View {
    let graph: FlowGraph
    private static let box = CGSize(width: 120, height: 44)
    private static let gap: CGFloat = 72
    private static let level: CGFloat = 40

    var body: some View {
        let places = layout()
        let size = places.values.reduce(CGSize.zero) { CGSize(width: max($0.width, $1.x + Self.box.width / 2), height: max($0.height, $1.y + Self.box.height / 2)) }
        ZStack(alignment: .topLeading) {
            Canvas { context, _ in
                for edge in graph.edges {
                    guard let from = places[edge.from], let to = places[edge.to] else { continue }
                    var path = Path()
                    path.move(to: from)
                    if graph.horizontal {
                        let middle = (from.x + to.x) / 2
                        path.addLine(to: CGPoint(x: middle, y: from.y))
                        path.addLine(to: CGPoint(x: middle, y: to.y))
                    } else {
                        let middle = turn(from, to)
                        path.addLine(to: CGPoint(x: from.x, y: middle))
                        path.addLine(to: CGPoint(x: to.x, y: middle))
                    }
                    path.addLine(to: to)
                    context.stroke(path, with: .color(Tone.muted), style: StrokeStyle(lineWidth: 1.5, dash: edge.dashed ? [4, 4] : []))
                }
            }
            ForEach(graph.edges, id: \.self) { edge in
                if let label = edge.label, !label.isEmpty, let from = places[edge.from], let to = places[edge.to] {
                    Text(label).type(.meta, Tone.muted).fixedSize()
                        .position(graph.horizontal ? CGPoint(x: (from.x + to.x) / 2 + 16, y: to.y - 10) : CGPoint(x: to.x + 16, y: turn(from, to) + 21))
                }
            }
            ForEach(graph.nodes, id: \.id) { node in
                Text(node.label)
                    .type(.label, foreground(node))
                    .lineLimit(2)
                    .multilineTextAlignment(.center)
                    .minimumScaleFactor(0.7)
                    .padding(.horizontal, 8)
                    .frame(width: Self.box.width, height: Self.box.height)
                    .background(fill(node), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .background(Tone.background, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .position(places[node.id] ?? .zero)
            }
        }
        .frame(width: size.width, height: size.height, alignment: .topLeading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
    }

    /// Where a connector turns sideways: just under its parent when the rows are apart.
    private func turn(_ from: CGPoint, _ to: CGPoint) -> CGFloat { from.y + Self.box.height / 2 + 8 }

    private var spoken: String {
        let names = Dictionary(graph.nodes.map { ($0.id, $0.label) }, uniquingKeysWith: { first, _ in first })
        return "Flowchart. " + graph.edges.map { "\(names[$0.from] ?? $0.from) to \(names[$0.to] ?? $0.to)" + ($0.label.map { ", \($0)" } ?? "") }.joined(separator: ". ")
    }

    private func foreground(_ node: FlowGraph.Node) -> Color {
        node.color.map { VisualView.color($0) } ?? (node.shape == .decision ? Tone.warning : Tone.text)
    }

    private func fill(_ node: FlowGraph.Node) -> Color {
        if node.color == nil, node.shape != .decision { return Tone.raised }
        return foreground(node).opacity(0.14)
    }

    /// Centres of the boxes. A row is centred on the widest one.
    private func layout() -> [String: CGPoint] {
        let ranks = graph.ranks
        let rows = Dictionary(grouping: graph.nodes, by: { ranks[$0.id] ?? 0 })
        let widest = rows.values.map(\.count).max() ?? 1
        let along = graph.horizontal ? Self.box.width : Self.box.height
        let across = graph.horizontal ? Self.box.height : Self.box.width
        let span = CGFloat(widest) * across + CGFloat(widest - 1) * Self.gap
        var places: [String: CGPoint] = [:]
        var depth: CGFloat = 0
        for rank in rows.keys.sorted() {
            let nodes = rows[rank] ?? []
            // A row reached by an arrow with words on it needs room for them.
            if rank > 0 { depth += graph.edges.contains { edge in edge.label != nil && nodes.contains { $0.id == edge.to } } ? Self.level + 10 : Self.level }
            let width = CGFloat(nodes.count) * across + CGFloat(nodes.count - 1) * Self.gap
            for (index, node) in nodes.enumerated() {
                let side = (span - width) / 2 + CGFloat(index) * (across + Self.gap) + across / 2
                places[node.id] = graph.horizontal ? CGPoint(x: depth + along / 2, y: side) : CGPoint(x: side, y: depth + along / 2)
            }
            depth += along
        }
        return places
    }
}
