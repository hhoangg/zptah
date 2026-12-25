import SwiftUI

/// S156 Diagram viewer and S157, the diagram as source.
struct DiagramScreen: View {
    let store: AppStore
    let ref: DiagramRef
    @State private var showsSource: Bool
    @State private var zoom: CGFloat = 1
    @State private var pinched: CGFloat = 1
    @State private var offset: CGSize = .zero
    @State private var dragged: CGSize = .zero
    @Environment(\.dismiss) private var dismiss
    private let graph: Result<FlowGraph, FlowGraph.Problem>

    init(store: AppStore, ref: DiagramRef) {
        self.store = store
        self.ref = ref
        do { graph = .success(try FlowGraph.parse(ref.source)) } catch { graph = .failure(error as? FlowGraph.Problem ?? .tooLarge) }
        _showsSource = State(initialValue: (try? graph.get()) == nil || ref.alsoShows != nil)
    }

    var body: some View {
        Page(title: ref.title, subtitle: ref.byline, action: (.close, "Close", { dismiss() }), scrolls: showsSource) {
            if showsSource { source } else if case .success(let graph) = graph { viewer(graph) }
        } footer: {
            if !showsSource { Color.clear.frame(height: 57) }
        }
    }

    @ViewBuilder private func viewer(_ graph: FlowGraph) -> some View {
        FlowchartView(graph: graph)
            // The design sets the drawing a little above the middle.
            .padding(.bottom, 16)
            .scaleEffect(zoom * pinched)
            .offset(x: offset.width + dragged.width, y: offset.height + dragged.height)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .background(Tone.sheet)
            .clipShape(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Metric.cardRadius, style: .continuous).strokeBorder(Tone.border, lineWidth: 1))
            .gesture(MagnifyGesture().onChanged { pinched = $0.magnification }.onEnded { _ in set(zoom * pinched); pinched = 1 })
            .simultaneousGesture(DragGesture().onChanged { dragged = $0.translation }.onEnded { _ in
                offset.width += dragged.width; offset.height += dragged.height; dragged = .zero
            })
            .onTapGesture(count: 2) { fit() }
            .padding(.bottom, 12)
        HStack(spacing: 0) {
            tool(.minus, "Zoom out") { set(zoom / 1.25) }
            Text("\(Int((zoom * pinched * 100).rounded()))%").type(.label, Tone.muted).frame(maxWidth: .infinity)
            tool(.add, "Zoom in") { set(zoom * 1.25) }
            tool(.fit, "Fit") { fit() }
            tool(.code, "Show the source") { showsSource = true }
            tool(.copy, "Copy the source") { copy() }
        }
        .background(Tone.surface, in: Capsule())
        Text("Drag to pan, pinch to zoom, double tap to fit.").type(.meta, Tone.muted).padding(.top, 10)
    }

    @ViewBuilder private var source: some View {
        if case .failure(let problem) = graph {
            banner(problem).padding(.bottom, 14)
        }
        // Blank lines at the end say nothing, and a huge source shows its start.
        CodeBlock(text: ref.source.trimmingCharacters(in: .whitespacesAndNewlines).split(separator: "\n", omittingEmptySubsequences: false).prefix(FlowGraph.maxLines).joined(separator: "\n"))
        if let also = ref.alsoShows {
            Text("When the source has a mistake").type(.meta, Tone.muted).padding(.horizontal, 4).padding(.top, 16).padding(.bottom, 8)
            Banner(icon: .warning, title: "Could not draw this diagram", subtitle: also, style: .danger)
        }
        RowGroup(rows, id: \.self) { row in
            Button {
                switch row {
                case "draw": showsSource = false
                case "copy": copy()
                default: store.reply("Please fix the diagram “\(ref.title)”.", in: ref.chat)
                }
            } label: {
                ListRow(icon: row == "draw" ? .diagram : row == "copy" ? .copy : .reply, title: row == "draw" ? "Show the diagram" : row == "copy" ? "Copy the source" : "Ask \(ref.chat.title) to fix it", trailing: .none)
            }
            .buttonStyle(RowButtonStyle())
        }
        .padding(.top, 16)
    }

    private var rows: [String] {
        if case .success = graph, ref.alsoShows == nil { return ["draw", "copy"] }
        return ref.chat.kind == .mono ? ["copy", "fix"] : ["copy"]
    }

    private func banner(_ problem: FlowGraph.Problem) -> Banner {
        switch problem {
        case .tooLarge: Banner(icon: .diagram, title: "This diagram is too large to draw", subtitle: "The limit is 32 KB or 512 lines.", style: .warning)
        case .otherType(let type): Banner(icon: .diagram, title: "The phone cannot draw this type", subtitle: "“\(type)” diagrams can be seen on the computer.", style: .warning)
        case .mistake(let line, let what): Banner(icon: .warning, title: "Could not draw this diagram", subtitle: "Line \(line): \(what).", style: .danger)
        }
    }

    private func tool(_ icon: IconName, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Icon(icon).frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle()) }
            .buttonStyle(PressableStyle())
            .accessibilityLabel(label)
    }

    private func set(_ value: CGFloat) { zoom = min(max(value, 0.5), 4) }
    private func fit() { zoom = 1; offset = .zero }

    private func copy() {
        UIPasteboard.general.string = ref.source
        store.toast = "Source copied"
    }
}
