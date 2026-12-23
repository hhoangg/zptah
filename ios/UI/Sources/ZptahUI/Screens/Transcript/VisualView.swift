import SwiftUI

/// A visual of the computer, drawn natively. Taps go back to the computer as `handler` and value.
struct VisualView: View {
    let node: VisualNode
    let onEvent: ((String, VisualValue) -> Void)?

    var body: some View {
        content(node)
    }

    static func color(_ name: String?) -> Color {
        switch name {
        case "muted": Tone.muted
        case "faint": Tone.faint
        case "accent", "series1": Tone.accent
        case "positive", "series2": Tone.success
        case "negative", "series4": Tone.danger
        case "warning", "series3": Tone.warning
        case "series5": Tone.soft
        case "series6": Tone.faint
        default: Tone.text
        }
    }

    private func content(_ node: VisualNode) -> AnyView {
        switch node {
        case .group(.card, let children):
            return AnyView(
                stack(children, spacing: 16)
                    .padding(EdgeInsets(top: 14, leading: 16, bottom: 14, trailing: 16))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Tone.surface, in: RoundedRectangle(cornerRadius: Metric.groupRadius, style: .continuous))
            )
        case .group(.column, let children):
            return AnyView(stack(children))
        case .group(.row, let children):
            // A row of figures sits in from the card's edge.
            let figures = children.allSatisfy { if case .stat = $0 { true } else { false } }
            return AnyView(
                HStack(alignment: .top, spacing: figures ? 27 : 12) {
                    ForEach(Array(children.enumerated()), id: \.offset) { _, child in content(child).frame(maxWidth: .infinity, alignment: .leading) }
                }
                .padding(.horizontal, figures ? 14 : 0)
                .padding(.top, figures ? 17 : 0)
                .padding(.bottom, figures ? 10 : 0)
            )
        case .group(.grid(let columns), let children):
            return AnyView(
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12, alignment: .topLeading), count: max(1, min(columns, 4))), alignment: .leading, spacing: 12) {
                    ForEach(Array(children.enumerated()), id: \.offset) { _, child in content(child) }
                }
            )
        case .text(let text, let size, let color):
            let style: TypeStyle = switch size {
            case "caption": .caption
            case "small": .meta
            case "subtitle": .headline
            case "title": .title
            case "hero": .display
            default: .body
            }
            return AnyView(Text(text).type(style, Self.color(color)))
        case .stat(let label, let value, let detail, let delta, let color):
            return AnyView(StatView(label: label, value: value, detail: detail, delta: delta, color: Self.color(color)))
        case .table(let columns, let rows):
            return AnyView(
                Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 6) {
                    GridRow { ForEach(Array(columns.enumerated()), id: \.offset) { _, name in Text(name).type(.caption, Tone.muted) } }
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                        GridRow { ForEach(Array(row.enumerated()), id: \.offset) { _, cell in Text(cell).type(.meta) } }
                    }
                }
            )
        case .chart(let type, let series, let labels, let height):
            return AnyView(ChartView(type: type, series: series, labels: labels, height: height))
        case .gauge(let label, let value, let min, let max, let unit):
            return AnyView(ProgressPart(label: label, value: value - min, max: max - min, detail: "\(Self.number(value))\(unit ?? "")", color: Tone.accent))
        case .progress(let label, let value, let max, let detail):
            return AnyView(ProgressPart(label: label, value: value, max: max, detail: detail, color: Tone.accent))
        case .donut(let slices, let label, let value):
            return AnyView(DonutView(slices: slices, label: label, value: value))
        case .button(let label, let handler, let disabled):
            return AnyView(
                Button(label) { onEvent?(handler, .none) }
                    .buttonStyle(PillButtonStyle(height: 50))
                    .disabled(disabled || onEvent == nil)
                    .padding(.top, 6)
                    .padding(.bottom, 8)
            )
        case .toggle(let label, let value, let handler):
            return AnyView(
                Toggle(isOn: Binding(get: { value }, set: { onEvent?(handler, .bool($0)) })) { Text(label).type(.row) }
                    .toggleStyle(PillToggleStyle())
                    .disabled(onEvent == nil)
            )
        case .input(let label, let value, let placeholder, let handler):
            return AnyView(InputPart(label: label, value: value, placeholder: placeholder) { onEvent?(handler, .text($0)) }.disabled(onEvent == nil))
        case .select(let label, let options, let selected, let handler):
            return AnyView(
                HStack {
                    Text(label).type(.row)
                    Spacer()
                    Picker(label, selection: Binding(get: { selected }, set: { onEvent?(handler, .number(Double($0))) })) {
                        ForEach(Array(options.enumerated()), id: \.offset) { index, option in Text(option).tag(index) }
                    }
                    .tint(Tone.accent)
                }
                .disabled(onEvent == nil)
            )
        case .slider(let label, let value, let min, let max, let step, let handler, let prefix):
            return AnyView(SliderPart(label: label, value: value, range: min...Swift.max(min + 1, max), step: step, prefix: prefix) { onEvent?(handler, .number($0)) }.disabled(onEvent == nil))
        case .tabs(let labels, let selected, let handler):
            return AnyView(
                HStack(spacing: 4) {
                    ForEach(Array(labels.enumerated()), id: \.offset) { index, label in
                        Button { onEvent?(handler, .number(Double(index))) } label: {
                            Text(label).type(.label, index == selected ? Tone.text : Tone.muted)
                                .lineLimit(1)
                                .frame(maxWidth: .infinity, minHeight: 36)
                                .background(index == selected ? Tone.rail : .clear, in: Capsule())
                                .touchTarget(height: 36)
                        }
                        .buttonStyle(PressableStyle())
                        .accessibilityAddTraits(index == selected ? .isSelected : [])
                    }
                }
                .padding(3)
                .padding(.top, -6)
            )
        case .flow(let graph, let title):
            return AnyView(
                VStack(alignment: .leading, spacing: 8) {
                    if let title { Text(title).type(.headline) }
                    ScrollView([.horizontal, .vertical], showsIndicators: false) { FlowchartView(graph: graph) }.frame(maxHeight: 360)
                }
            )
        case .unsupported:
            return AnyView(Text("Part of this visual can be seen on the computer only.").type(.meta, Tone.muted))
        }
    }

    private func stack(_ children: [VisualNode], spacing: CGFloat = 14) -> some View {
        VStack(alignment: .leading, spacing: spacing) {
            ForEach(Array(children.enumerated()), id: \.offset) { _, child in content(child) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    static func number(_ value: Double) -> String {
        value.rounded() == value && abs(value) < 1e12 ? String(Int(value)) : String(format: "%.2f", value)
    }
}

private struct StatView: View {
    let label: String
    let value: String
    let detail: String?
    let delta: String?
    let color: Color

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                if let detail {
                    // Value first, what it is under it: the small figures of a row.
                    Text(value).type(.title, color)
                    Text(detail).type(.caption, Tone.muted)
                } else {
                    Text(label).type(.meta, Tone.muted)
                    Text(value).type(.number, color)
                }
            }
            if let delta {
                Spacer(minLength: 0)
                StatusPill(text: delta, style: delta.hasPrefix("-") || delta.hasPrefix("−") ? .danger : .success).padding(.bottom, 5)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

private struct ChartView: View {
    let type: String
    let series: [VisualNode.Series]
    let labels: [String]
    let height: Double

    var body: some View {
        let top = max(series.flatMap(\.values).max() ?? 1, 0.000001)
        let tall = CGFloat(min(max(height, 60), 320))
        VStack(spacing: 7) {
            if type == "bar" {
                HStack(alignment: .bottom, spacing: 13) {
                    ForEach(0..<count, id: \.self) { index in
                        HStack(alignment: .bottom, spacing: 2) {
                            ForEach(Array(series.enumerated()), id: \.offset) { _, one in
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .fill(series.count == 1 ? (index == count - 1 ? Tone.accent : Tone.rail) : VisualView.color(one.color))
                                    .frame(height: max(2, CGFloat(index < one.values.count ? max(one.values[index], 0) / top : 0) * tall))
                            }
                        }
                        .frame(maxWidth: .infinity)
                    }
                }
                .frame(height: tall, alignment: .bottom)
            } else {
                Canvas { context, size in
                    for one in series where one.values.count > 1 {
                        var path = Path()
                        for (index, value) in one.values.enumerated() {
                            let point = CGPoint(x: size.width * CGFloat(index) / CGFloat(one.values.count - 1), y: size.height * (1 - CGFloat(max(value, 0) / top)))
                            if index == 0 { path.move(to: point) } else { path.addLine(to: point) }
                        }
                        context.stroke(path, with: .color(VisualView.color(one.color ?? "accent")), lineWidth: 2)
                        if type == "area" {
                            path.addLine(to: CGPoint(x: size.width, y: size.height))
                            path.addLine(to: CGPoint(x: 0, y: size.height))
                            context.fill(path, with: .color(VisualView.color(one.color ?? "accent").opacity(0.18)))
                        }
                    }
                }
                .frame(height: tall)
            }
            if !labels.isEmpty {
                HStack(spacing: 13) {
                    ForEach(Array(labels.enumerated()), id: \.offset) { _, label in
                        Text(label).type(.micro, Tone.muted).lineLimit(1).frame(maxWidth: .infinity)
                    }
                }
            }
        }
        .padding(.horizontal, 4)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(series.map { one in "\(one.label): " + zip(labels, one.values).map { "\($0) \(VisualView.number($1))" }.joined(separator: ", ") }.joined(separator: ". "))
    }

    private var count: Int { series.map(\.values.count).max() ?? 0 }
}

private struct ProgressPart: View {
    let label: String
    let value: Double
    let max: Double
    let detail: String?
    let color: Color

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(label).type(.meta, Tone.soft)
                Spacer()
                if let detail { Text(detail).type(.meta) }
            }
            GeometryReader { space in
                Capsule().fill(Tone.rail)
                    .overlay(alignment: .leading) { Capsule().fill(color).frame(width: space.size.width * CGFloat(Swift.min(1, Swift.max(0, max > 0 ? value / max : 0)))) }
            }
            .frame(height: 6)
        }
        .accessibilityElement(children: .combine)
    }
}

private struct DonutView: View {
    let slices: [VisualNode.Slice]
    let label: String?
    let value: String?

    var body: some View {
        let total = slices.map { max($0.value, 0) }.reduce(0, +)
        HStack(spacing: 16) {
            ZStack {
                ForEach(Array(slices.enumerated()), id: \.offset) { index, slice in
                    let start = slices.prefix(index).map { max($0.value, 0) }.reduce(0, +) / max(total, 0.000001)
                    Circle().trim(from: start, to: start + max(slice.value, 0) / max(total, 0.000001))
                        .stroke(VisualView.color(slice.color ?? "series\(index % 6 + 1)"), lineWidth: 14)
                        .rotationEffect(.degrees(-90))
                }
                if let value { Text(value).type(.headline) }
            }
            .frame(width: 92, height: 92)
            VStack(alignment: .leading, spacing: 4) {
                if let label { Text(label).type(.meta, Tone.soft) }
                ForEach(Array(slices.enumerated()), id: \.offset) { index, slice in
                    HStack(spacing: 6) {
                        Circle().fill(VisualView.color(slice.color ?? "series\(index % 6 + 1)")).frame(width: 8, height: 8)
                        Text("\(slice.label) \(VisualView.number(slice.value))").type(.meta)
                    }
                }
            }
        }
        .accessibilityElement(children: .combine)
    }
}

private struct SliderPart: View {
    let label: String
    let value: Double
    let range: ClosedRange<Double>
    let step: Double
    let prefix: String
    let commit: (Double) -> Void
    @State private var dragged: Double?

    private var interval: Double { step > 0 ? step : (range.upperBound - range.lowerBound) / 100 }

    private func snapped(_ value: Double) -> Double {
        min(range.upperBound, max(range.lowerBound, (value / interval).rounded() * interval))
    }

    /// The design's thin track with a round knob.
    private var track: some View {
        GeometryReader { space in
            let part = CGFloat((snapped(dragged ?? value) - range.lowerBound) / (range.upperBound - range.lowerBound))
            let travel = space.size.width - 24
            ZStack(alignment: .leading) {
                Capsule().fill(Tone.rail).frame(height: 6)
                Capsule().fill(Tone.accent).frame(width: 12 + travel * part, height: 6)
                Circle().fill(Tone.inverseSurface).frame(width: 24, height: 24).offset(x: travel * part)
            }
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { dragged = snapped(range.lowerBound + Double(min(1, max(0, ($0.location.x - 12) / travel))) * (range.upperBound - range.lowerBound)) }
                .onEnded { _ in if let chosen = dragged { commit(chosen) } })
        }
        .frame(height: 28)
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityValue("\(prefix)\(VisualView.number(dragged ?? value))")
        .accessibilityAdjustableAction { direction in
            let next = snapped((dragged ?? value) + (direction == .increment ? interval : -interval))
            dragged = next
            commit(next)
        }
    }

    var body: some View {
        VStack(spacing: 3) {
            HStack {
                Text(label).type(.meta, Tone.soft)
                Spacer()
                Text("\(prefix)\(VisualView.number(dragged ?? value))").type(.metaMedium)
            }
            track
        }
        .onChange(of: value) { dragged = nil }
    }
}

private struct InputPart: View {
    let label: String
    let value: String
    let placeholder: String?
    let commit: (String) -> Void
    @State private var typed: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(label).type(.meta, Tone.soft)
            TextField(placeholder ?? "", text: Binding(get: { typed ?? value }, set: { typed = $0 }))
                .type(.body)
                .onSubmit { if let typed { commit(typed) } }
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .background(Tone.raised, in: RoundedRectangle(cornerRadius: Metric.wellRadius, style: .continuous))
                .accessibilityLabel(label)
        }
    }
}
