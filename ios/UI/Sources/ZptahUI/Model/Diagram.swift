import Foundation

/// A small flowchart: what the phone can draw by itself. Mermaid has many more diagram types; for those the screen
/// shows the source.
public struct FlowGraph: Hashable, Sendable {
    public struct Node: Hashable, Sendable {
        public enum Shape: Hashable, Sendable { case box, decision }

        public var id: String
        public var label: String
        public var shape: Shape
        /// A theme colour name, when the source or the visual gives one.
        public var color: String?

        public init(id: String, label: String, shape: Shape = .box, color: String? = nil) {
            self.id = id
            self.label = label
            self.shape = shape
            self.color = color
        }
    }

    public struct Edge: Hashable, Sendable {
        public var from: String
        public var to: String
        public var label: String?
        public var dashed: Bool

        public init(from: String, to: String, label: String? = nil, dashed: Bool = false) {
            self.from = from
            self.to = to
            self.label = label
            self.dashed = dashed
        }
    }

    public var horizontal: Bool
    public var nodes: [Node]
    public var edges: [Edge]

    public init(horizontal: Bool = false, nodes: [Node], edges: [Edge]) {
        self.horizontal = horizontal
        self.nodes = nodes
        self.edges = edges
    }

    /// The row of each node: one more than its deepest parent. Edges that close a loop are not counted.
    public var ranks: [String: Int] {
        var rank = Dictionary(uniqueKeysWithValues: nodes.map { ($0.id, 0) })
        var forward: [Edge] = []
        var seen: [String: [String]] = [:]
        func reaches(_ from: String, _ to: String, _ visited: inout Set<String>) -> Bool {
            from == to || (seen[from] ?? []).contains { visited.insert($0).inserted && reaches($0, to, &visited) }
        }
        for edge in edges {
            var visited: Set<String> = []
            if reaches(edge.to, edge.from, &visited) { continue }
            seen[edge.from, default: []].append(edge.to)
            forward.append(edge)
        }
        for _ in nodes {
            var changed = false
            for edge in forward where rank[edge.to, default: 0] <= rank[edge.from, default: 0] {
                rank[edge.to] = rank[edge.from, default: 0] + 1
                changed = true
            }
            if !changed { break }
        }
        return rank
    }

    public enum Problem: Error, Hashable, Sendable {
        case tooLarge
        /// A type of diagram other than a flowchart.
        case otherType(String)
        case mistake(line: Int, String)
    }

    /// The web app's bounds for a Mermaid block.
    public static let maxBytes = 32 * 1024
    public static let maxLines = 512
    static let maxNodes = 120

    /// `flowchart TD` / `graph LR` with boxes, decisions and arrows. Anything else is a problem, never a guess.
    public static func parse(_ source: String) throws -> FlowGraph {
        let lines = source.split(separator: "\n", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespaces) }
        if source.utf8.count > maxBytes || lines.count > maxLines { throw Problem.tooLarge }
        guard let start = lines.firstIndex(where: { !$0.isEmpty && !$0.hasPrefix("%%") }) else { throw Problem.mistake(line: 1, "the diagram is empty") }
        let head = lines[start].split(separator: " ").map(String.init)
        guard ["flowchart", "graph"].contains(head[0]) else { throw Problem.otherType(head[0]) }
        var graph = FlowGraph(horizontal: head.count > 1 && ["LR", "RL"].contains(head[1]), nodes: [], edges: [])
        var index: [String: Int] = [:]

        let node = #/^([A-Za-z0-9_]+)(?:\[([^\]]*)\]|\{([^}]*)\}|\(\(([^)]*)\)\)|\(([^)]*)\))?/#
        let arrow = #/^\s*(-\.->|-\.\s+[^.]+?\s+\.->|-->|---|==>|--\s+[^->|]+?\s+-->)(?:\|([^|]*)\|)?\s*/#

        for (offset, line) in lines.enumerated() where offset > start {
            if let style = line.wholeMatch(of: #/style\s+([A-Za-z0-9_]+)\s+fill:(accent|positive|negative|warning)\b.*/#) {
                if let at = index[String(style.1)] { graph.nodes[at].color = String(style.2) }
                continue
            }
            if line.isEmpty || line.hasPrefix("%%") || ["style ", "classDef ", "class ", "linkStyle "].contains(where: line.hasPrefix) { continue }
            var rest = Substring(line.hasSuffix(";") ? String(line.dropLast()) : line)
            func readNode() throws -> String {
                guard let match = rest.prefixMatch(of: node) else { throw Problem.mistake(line: offset + 1, "a box is missing") }
                let id = String(match.1)
                let decision = match.3
                let label = (match.2 ?? decision ?? match.4 ?? match.5).map { String($0).trimmingCharacters(in: CharacterSet(charactersIn: "\"")) }
                if let at = index[id] {
                    if let label { graph.nodes[at].label = label }
                    if decision != nil { graph.nodes[at].shape = .decision }
                } else {
                    index[id] = graph.nodes.count
                    graph.nodes.append(.init(id: id, label: label ?? id, shape: decision != nil ? .decision : .box))
                    if graph.nodes.count > maxNodes { throw Problem.tooLarge }
                }
                rest = rest[match.range.upperBound...]
                return id
            }
            var from = try readNode()
            while !rest.trimmingCharacters(in: .whitespaces).isEmpty {
                guard let match = rest.prefixMatch(of: arrow) else { throw Problem.mistake(line: offset + 1, "an arrow is not written right") }
                let text = String(match.1)
                var label = match.2.map(String.init)
                if label == nil, text.hasPrefix("-- ") { label = String(text.dropFirst(2).dropLast(3)).trimmingCharacters(in: .whitespaces) }
                if label == nil, text.hasPrefix("-. ") { label = String(text.dropFirst(2).dropLast(3)).trimmingCharacters(in: .whitespaces) }
                rest = rest[match.range.upperBound...]
                if rest.isEmpty { throw Problem.mistake(line: offset + 1, "an arrow has no end") }
                let to = try readNode()
                graph.edges.append(.init(from: from, to: to, label: label, dashed: text.hasPrefix("-.")))
                from = to
            }
        }
        if graph.nodes.isEmpty { throw Problem.mistake(line: start + 1, "the diagram has no boxes") }
        return graph
    }
}
